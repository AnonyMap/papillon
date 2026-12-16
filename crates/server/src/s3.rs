//! Path-style S3 requests. Signed URLs must never appear in errors or logs.
use crate::config::Config;
use anyhow::{bail, ensure, Result};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use sha2::{Digest, Sha256};
use std::{io::Read, time::Duration};

const TIMEOUT: Duration = Duration::from_secs(120);

const MARKER: &str = "documents/.papillon-environment";

fn environment(c: &mut impl postgres::GenericClient) -> Result<String> {
    let row = c.query_one(
        "select value #>> '{}' from pp_setting where key='document-environment'",
        &[],
    )?;
    let id = uuid::Uuid::parse_str(row.try_get(0)?)?;
    Ok(format!("papillon:{id}"))
}

fn referenced(c: &mut impl postgres::GenericClient, key: &str) -> Result<bool> {
    Ok(c.query_one(
        "select exists(select 1 from pp_document where object_key=$1)
         or exists(select 1 from pp_document_version where object_key=$1)",
        &[&key],
    )?
    .get(0))
}

pub struct Store {
    bucket: Bucket,
    keys: Credentials,
    http: ureq::Agent,
}

impl Store {
    pub fn new(cfg: &Config) -> Result<Self> {
        for k in [
            "s3.endpoint",
            "s3.bucket",
            "s3.access-key",
            "s3.secret-key",
            "s3.region",
        ] {
            ensure!(
                !cfg.get(k).is_empty(),
                "Missing {k} for S3 document storage"
            );
        }
        let endpoint = cfg.get("s3.endpoint").parse::<url::Url>()?;
        ensure!(
            endpoint.username().is_empty()
                && endpoint.password().is_none()
                && endpoint.query().is_none()
                && endpoint.fragment().is_none(),
            "Use a plain S3 endpoint without credentials or query"
        );
        let bucket = Bucket::new(
            endpoint,
            UrlStyle::Path,
            cfg.get("s3.bucket").to_owned(),
            cfg.get("s3.region").to_owned(),
        )?;
        Ok(Self {
            bucket,
            keys: Credentials::new(cfg.get("s3.access-key"), cfg.get("s3.secret-key")),
            http: ureq::AgentBuilder::new()
                .redirects(0)
                .timeout(TIMEOUT)
                .build(),
        })
    }

    fn response(r: Result<ureq::Response, ureq::Error>) -> Result<ureq::Response> {
        match r {
            Ok(r) if (200..300).contains(&r.status()) => Ok(r),
            Ok(r) | Err(ureq::Error::Status(_, r)) => bail!("S3 returned HTTP {}", r.status()),
            Err(_) => bail!("Could not reach document storage"),
        }
    }

    pub fn get(&self, key: &str, size: i64) -> Result<Vec<u8>> {
        let url = self.bucket.get_object(Some(&self.keys), key).sign(TIMEOUT);
        let mut data = Vec::new();
        Self::response(self.http.get(url.as_str()).call())?
            .into_reader()
            .take(u64::try_from(size)? + 1)
            .read_to_end(&mut data)?;
        ensure!(
            data.len() as i64 == size && path(&data) == key,
            "Document storage returned damaged content"
        );
        Ok(data)
    }

    // Only a definite 404 can initiate a claim. A malformed marker, a read
    // error or another database's marker must never be overwritten.
    fn marked(&self, owner: &str) -> Result<bool> {
        let url = self
            .bucket
            .get_object(Some(&self.keys), MARKER)
            .sign(TIMEOUT);
        let response = match self.http.get(url.as_str()).call() {
            Err(ureq::Error::Status(404, _)) => return Ok(false),
            r => Self::response(r)?,
        };
        let mut data = Vec::new();
        response
            .into_reader()
            .take(owner.len() as u64 + 1)
            .read_to_end(&mut data)?;
        ensure!(
            data == owner.as_bytes(),
            "S3 bucket has a different or invalid environment marker"
        );
        Ok(true)
    }

    fn require_marker(&self, owner: &str) -> Result<()> {
        ensure!(
            self.marked(owner)?,
            "Missing S3 environment marker. Check the bucket and run migrate-documents"
        );
        Ok(())
    }

    // Writers can initialize a new bucket. Only migrate-documents may adopt
    // an existing one, and only if every Papillon key belongs to this database.
    fn claim(&self, c: &mut impl postgres::GenericClient, migrate: bool) -> Result<()> {
        let owner = environment(c)?;
        if self.marked(&owner)? {
            return Ok(());
        }
        let mut token = None;
        loop {
            let (keys, next) = self.page(token.as_deref())?;
            for key in keys {
                ensure!(
                    migrate,
                    "Unmarked S3 bucket contains documents. Check it and run migrate-documents"
                );
                ensure!(
                    referenced(c, &key)?,
                    "Cannot mark S3 bucket with unknown document {key}"
                );
            }
            if next.is_none() {
                break;
            }
            token = next;
        }
        // Conditional creation arbitrates even between unrelated databases.
        let mut request = self.bucket.put_object(Some(&self.keys), MARKER);
        request.headers_mut().insert("if-none-match", "*");
        let url = request.sign(TIMEOUT);
        match self
            .http
            .put(url.as_str())
            .set("If-None-Match", "*")
            .send_bytes(owner.as_bytes())
        {
            Err(ureq::Error::Status(412, _)) => {} // Another writer got there first.
            r => {
                Self::response(r)?;
            }
        }
        self.require_marker(&owner)
    }

    /// The caller's transaction holds this lock through the metadata write.
    pub fn put(&self, tx: &mut impl postgres::GenericClient, bytes: &[u8]) -> Result<String> {
        // An upgraded environment's bucket has documents and no marker until migrate-documents adopts it.
        // Keys are content hashes, so writing is safe either way: only the sweep needs the marker
        if let Err(e) = self.claim(tx, false) { eprintln!("WARN S3: {e}") }
        let key = path(bytes);
        tx.query_one(
            "select pg_advisory_xact_lock_shared(hashtextextended($1,7271003))",
            &[&key],
        )?;
        let url = self.bucket.put_object(Some(&self.keys), &key).sign(TIMEOUT);
        Self::response(self.http.put(url.as_str()).send_bytes(bytes))?;
        Ok(key)
    }
}

pub fn path(bytes: &[u8]) -> String {
    format!("documents/{:x}", Sha256::digest(bytes))
}

/// Lock and verify one version at a time. A retry resumes at the first remaining row.
pub fn migrate(cfg: &Config, to_db: bool) -> Result<()> {
    let store = Store::new(cfg)?;
    let mut c = crate::db::pool(cfg)?.get()?;
    if !to_db {
        store.claim(&mut *c, true)?;
    }
    let mut count = 0;
    for table in ["pp_document", "pp_document_version"] {
        let condition = if to_db { "is not null" } else { "is null" };
        let select = format!("select id,version,bytes,object_key,size from {table} where object_key {condition} and ($1::text is null or (id,version)>($1,$2)) order by id,version limit 1 for update");
        let update =
            format!("update {table} set bytes=$3,object_key=$4 where id=$1 and version=$2");
        let (mut after, mut version) = (None::<String>, 0i32);
        loop {
            let mut tx = c.transaction()?;
            let Some(row) = tx.query_opt(&select, &[&after, &version])? else {
                break;
            };
            let size = row.get(4);
            let (bytes, key) = if to_db {
                (store.get(row.get(3), size)?, None)
            } else {
                let key = store.put(&mut tx, row.get(2))?;
                store.get(&key, size)?;
                (vec![], Some(key))
            };
            after = Some(row.get(0));
            version = row.get(1);
            tx.execute(&update, &[&after, &version, &bytes, &key])?;
            tx.commit()?;
            count += 1;
        }
    }
    println!("Moved {count} document versions");
    Ok(())
}

impl Store {
    /// ListObjectsV2 at the bucket root. Only accept full keys generated by path().
    fn page(&self, token: Option<&str>) -> Result<(Vec<String>, Option<String>)> {
        let mut request = self.bucket.get_object(Some(&self.keys), "");
        request.query_mut().insert("list-type", "2");
        request.query_mut().insert("prefix", "documents/");
        if let Some(t) = token {
            request.query_mut().insert("continuation-token", t);
        }
        let url = request.sign(TIMEOUT);
        let mut xml = String::new();
        Self::response(self.http.get(url.as_str()).call())?
            .into_reader()
            .take(8 << 20)
            .read_to_string(&mut xml)?;
        let doc = roxmltree::Document::parse(&xml)?;
        let root = doc.root_element();
        ensure!(
            root.has_tag_name("ListBucketResult"),
            "Unexpected S3 listing"
        );
        let text = |name: &str| {
            root.children()
                .find(|n| n.has_tag_name(name))
                .and_then(|n| n.text())
        };
        let next = match text("IsTruncated") {
            Some("false") => None,
            Some("true") => {
                let t = text("NextContinuationToken").unwrap_or("");
                ensure!(
                    !t.is_empty() && token != Some(t),
                    "Invalid S3 continuation token"
                );
                Some(t.to_owned())
            }
            _ => bail!("Incomplete S3 listing"),
        };
        let keys = root
            .children()
            .filter(|n| n.has_tag_name("Contents"))
            .filter_map(|n| n.children().find(|n| n.has_tag_name("Key"))?.text())
            .filter(|key| {
                key.strip_prefix("documents/").is_some_and(|s| {
                    s.len() == 64
                        && s.bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                })
            })
            .map(str::to_owned)
            .collect();
        Ok((keys, next))
    }
}

pub fn sweep(cfg: &Config, dry_run: bool) -> Result<()> {
    let store = Store::new(cfg)?;
    let mut c = crate::db::pool(cfg)?.get()?;
    let owner = environment(&mut *c)?;
    store.require_marker(&owner)?;
    let mut token = None;
    let mut count = 0;
    loop {
        let (keys, next) = store.page(token.as_deref())?;
        for key in keys {
            let mut tx = c.transaction()?;
            // Take a fresh snapshot AFTER the lock. A concurrent upload of the
            // same content either committed first or must put its bytes again.
            tx.query_one(
                "select pg_advisory_xact_lock(hashtextextended($1,7271003))",
                &[&key],
            )?;
            if !referenced(&mut tx, &key)? {
                if dry_run {
                    println!("Would delete {key}");
                } else {
                    store.require_marker(&owner)?;
                    let url = store
                        .bucket
                        .delete_object(Some(&store.keys), &key)
                        .sign(TIMEOUT);
                    Store::response(store.http.delete(url.as_str()).call())?;
                    println!("Deleted {key}");
                }
                count += 1;
            }
            tx.commit()?;
        }
        if next.is_none() {
            break;
        }
        token = next;
    }
    println!("{count} unreferenced objects");
    Ok(())
}
