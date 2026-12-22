//! Path-style S3 requests. Signed URLs must never appear in errors or logs.
use crate::config::Config;
use anyhow::{bail, ensure, Context, Result};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use sha2::{Digest, Sha256};
use std::{io::Read, time::Duration};

const TIMEOUT: Duration = Duration::from_secs(120);

const MARKER: &str = "documents/.papillon-environment";

enum Marker {
    Missing,
    Owned,
    Legacy(String), // ETag for a conditional upgrade
}

#[derive(PartialEq)]
enum Claim {
    Upload,
    Migrate,
    Adopt,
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
    environment_id: Option<uuid::Uuid>,
    bucket: Bucket,
    keys: Credentials,
    http: ureq::Agent,
}

/// Document storage didn't take or give a file. Nothing is wrong with the file, so trying again later can work.
#[derive(Debug)]
pub struct Unavailable(String);
impl std::fmt::Display for Unavailable { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str(&self.0) } }
impl std::error::Error for Unavailable {}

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
        let environment_id = match cfg.get("s3.environment-id") {
            "" => None, // Existing stores remain readable during upgrade.
            s => Some(uuid::Uuid::parse_str(s).context("s3.environment-id must be a UUID")?),
        };
        Ok(Self {
            environment_id,
            bucket,
            keys: Credentials::new(cfg.get("s3.access-key"), cfg.get("s3.secret-key")),
            http: crate::tls::http()
                .redirects(0)
                .timeout(TIMEOUT)
                .build(),
        })
    }

    fn response(r: Result<ureq::Response, ureq::Error>) -> Result<ureq::Response> {
        match r {
            Ok(r) if (200..300).contains(&r.status()) => Ok(r),
            // The store won't take this file however often it's asked. Any other refusal, such as a wrong key, is about the store
            Err(ureq::Error::Status(413, _)) => anyhow::bail!("Document storage says this file is too large"),
            Ok(r) | Err(ureq::Error::Status(_, r)) => Err(Unavailable(format!("S3 returned HTTP {}", r.status())).into()),
            Err(_) => Err(Unavailable("Could not reach document storage".into()).into()),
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

    // A database restore carries the database UUID but not the node setting.
    fn owner(&self, c: &mut impl postgres::GenericClient) -> Result<String> {
        let env = self
            .environment_id
            .context("Set s3.environment-id to a UUID unique to this environment")?;
        let row = c.query_one(
            "select value #>> '{}' from pp_setting where key='document-environment'",
            &[],
        )?;
        let id = uuid::Uuid::parse_str(row.try_get(0)?)?;
        Ok(format!("papillon:{id}:{env}"))
    }

    // Only a definite 404 can initiate a claim. Upgrade a database-only
    // marker only on explicit adoption and only if its ETag still matches.
    fn marker(&self, owner: &str, adopt: bool) -> Result<Marker> {
        let url = self
            .bucket
            .get_object(Some(&self.keys), MARKER)
            .sign(TIMEOUT);
        let response = match self.http.get(url.as_str()).call() {
            Err(ureq::Error::Status(404, _)) => return Ok(Marker::Missing),
            r => Self::response(r)?,
        };
        let etag = response.header("ETag").map(str::to_owned);
        let mut data = Vec::new();
        response
            .into_reader()
            .take(owner.len() as u64 + 1)
            .read_to_end(&mut data)?;
        if data == owner.as_bytes() {
            return Ok(Marker::Owned);
        }
        if owner
            .rsplit_once(':')
            .is_some_and(|(old, _)| data == old.as_bytes())
        {
            ensure!(
                adopt,
                "Legacy S3 marker. Verify bucket ownership and run migrate-documents --adopt"
            );
            let tag = etag.context("Cannot upgrade the S3 marker without an ETag")?;
            ensure!(
                tag.starts_with('"') && tag.ends_with('"') && !tag.contains(','),
                "Invalid S3 marker ETag"
            );
            return Ok(Marker::Legacy(tag));
        }
        bail!("S3 bucket has a different or invalid environment marker")
    }

    fn require_marker(&self, owner: &str) -> Result<()> {
        ensure!(
            matches!(self.marker(owner, false)?, Marker::Owned),
            "Missing S3 environment marker. Check the bucket and run migrate-documents"
        );
        Ok(())
    }

    // Files in the bucket that this database doesn't know. Once adopted, `documents sweep` deletes them.
    fn unknown(&self, c: &mut impl postgres::GenericClient) -> Result<Vec<String>> {
        let (mut token, mut unknown) = (None, Vec::new());
        loop {
            let (keys, next) = self.page(token.as_deref())?;
            for key in keys { if !referenced(c, &key)? { unknown.push(key) } }
            if next.is_none() { return Ok(unknown) }
            token = next;
        }
    }

    // Only explicit adoption permits keys missing from this database.
    fn check_unmarked(&self, c: &mut impl postgres::GenericClient, mode: Claim) -> Result<()> {
        let mut token = None;
        loop {
            let (keys, next) = self.page(token.as_deref())?;
            for key in keys {
                ensure!(
                    mode == Claim::Migrate,
                    "Unmarked S3 bucket contains documents. Check it and run migrate-documents"
                );
                ensure!(
                    referenced(c, &key)?,
                    "Unknown document {key}. Verify bucket ownership before using --adopt"
                );
            }
            if next.is_none() {
                return Ok(());
            }
            token = next;
        }
    }

    fn claim(&self, c: &mut impl postgres::GenericClient, mode: Claim) -> Result<()> {
        let owner = self.owner(c)?;
        let (header, condition) = match self.marker(&owner, mode == Claim::Adopt)? {
            Marker::Owned => return Ok(()),
            Marker::Legacy(tag) => ("if-match", tag),
            Marker::Missing => {
                if mode != Claim::Adopt {
                    self.check_unmarked(c, mode)?;
                }
                ("if-none-match", "*".to_owned())
            }
        };
        let mut request = self.bucket.put_object(Some(&self.keys), MARKER);
        request.headers_mut().insert(header, &condition);
        let url = request.sign(TIMEOUT);
        match self
            .http
            .put(url.as_str())
            .set(header, &condition)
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
        if let Err(e) = self.claim(tx, Claim::Upload) {
            eprintln!("WARN S3: {e}")
        }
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
pub fn migrate(cfg: &Config, to_db: bool, adopt: bool, yes: bool) -> Result<()> {
    let store = Store::new(cfg)?;
    let mut c = crate::db::pool(cfg)?.get()?;
    if !to_db {
        let owner = store.owner(&mut *c)?;
        if adopt && !matches!(store.marker(&owner, true)?, Marker::Owned) {
            let unknown = store.unknown(&mut *c)?;
            if !unknown.is_empty() {
                for key in unknown.iter().take(20) { println!("{key}") }
                if unknown.len() > 20 { println!("and {} more", unknown.len() - 20) }
                println!("This database doesn't know {} files in the bucket. They may belong to another environment, and `papillon documents sweep` would delete them.", unknown.len());
                ensure!(yes, "Check these files, then run migrate-documents --adopt --yes to adopt the bucket anyway");
            }
        }
        store.claim(&mut *c, if adopt { Claim::Adopt } else { Claim::Migrate })?;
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
        papillon_package::xml::check_depth(&xml, 128)?;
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
    let owner = store.owner(&mut *c)?;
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
