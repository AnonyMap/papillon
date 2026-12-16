//! Path-style S3 requests. Signed URLs must never appear in errors or logs.
use crate::config::Config;
use anyhow::{bail, ensure, Result};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use sha2::{Digest, Sha256};
use std::{io::Read, time::Duration};

const TIMEOUT: Duration = Duration::from_secs(120);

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

    pub fn put(&self, bytes: &[u8]) -> Result<String> {
        let key = path(bytes);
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
                let key = store.put(row.get(2))?;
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
