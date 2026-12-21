use anyhow::{Result, ensure};
use chrono::{DateTime, Utc};
use ring::digest::{Context, SHA256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

// Fixed recovery database names and local Docker sockets only.
struct Postgres {
    socket: String,
    container: String,
}

impl Postgres {
    fn local(container: String) -> Result<Self> {
        let endpoint = Command::new("docker")
            .args([
                "context",
                "inspect",
                "--format",
                "{{.Endpoints.docker.Host}}",
            ])
            .output()?;
        ensure!(endpoint.status.success(), "Docker context unavailable");
        let socket = String::from_utf8(endpoint.stdout)?.trim().to_owned();
        ensure!(
            socket.starts_with("unix:///"),
            "local Docker socket required"
        );
        Ok(Self { socket, container })
    }

    fn exec(&self, args: &[&str], input: Stdio, output: Stdio) -> Result<()> {
        let status = Command::new("docker")
            .args(["--host", &self.socket, "exec", "-i", &self.container])
            .args(args)
            .stdin(input)
            .stdout(output)
            .stderr(Stdio::null())
            .status()?;
        ensure!(status.success(), "local PostgreSQL {} failed", args[0]);
        Ok(())
    }

    fn run(&self, args: &[&str]) -> Result<()> {
        self.exec(args, Stdio::null(), Stdio::null())
    }

    fn backup(&self, root: &Path, db: &str) -> Result<String> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root)?;
        private(root, true)?;
        let tmp = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .prefix(".partial-")
            .tempdir_in(root)?;
        let mut dump = create(&tmp.path().join("database.dump"))?;
        self.exec(
            &[
                "pg_dump",
                "-U",
                "lightdesk",
                "-Fc",
                "--schema=public",
                "--exclude-table-data=public.youtube*",
                db,
            ],
            Stdio::null(),
            dump.try_clone()?.into(),
        )?;
        dump.sync_all()?;
        dump.rewind()?;
        let hash = checksum(&mut dump)?;
        let mut digest = create(&tmp.path().join("sha256"))?;
        digest.write_all(hash.as_bytes())?;
        digest.sync_all()?;
        let id = Utc::now().timestamp_micros().to_string();
        fs::rename(tmp.path(), root.join(&id))?;
        Ok(id)
    }

    fn restore(&self, root: &Path, id: &str) -> Result<String> {
        ensure!(valid_id(id), "invalid backup id");
        private(root, true)?;
        let path = root.join(id);
        private(&path, true)?;
        let file = path.join("database.dump");
        let digest = path.join("sha256");
        private(&file, false)?;
        private(&digest, false)?;
        ensure!(digest.metadata()?.len() == 64, "invalid checksum file");
        let mut dump = File::open(file)?;
        ensure!(
            checksum(&mut dump)? == fs::read_to_string(digest)?,
            "backup checksum mismatch"
        );
        dump.rewind()?;
        let name = format!("lightdesk_restore_{}", Utc::now().timestamp_micros());
        self.run(&["createdb", "-U", "lightdesk", "-T", "template0", &name])?;
        // Never replay pending sends or resume a stale account from a snapshot.
        let quarantine = "BEGIN;
            UPDATE instagram SET scheduled=false,next_run=NULL,publishing_paused=true,
                disabled=true,credential=NULL,issued_at=NULL,expires_at=NULL,older_cursor=NULL,
                inbox_binding=NULL,inbox_since=NULL;
            UPDATE publication_jobs SET
                phase=CASE WHEN phase='sending' THEN 'uncertain' ELSE 'cancelled' END
                WHERE phase IN ('queued','processing','sending');
            COMMIT;";
        // A public-schema dump recreates the empty public schema supplied by template0.
        let result = self
            .exec(
                &[
                    "pg_restore",
                    "-U",
                    "lightdesk",
                    "--no-owner",
                    "--no-acl",
                    "--single-transaction",
                    "--clean",
                    "--if-exists",
                    "-d",
                    &name,
                ],
                dump.into(),
                Stdio::null(),
            )
            .and_then(|_| {
                self.run(&[
                    "psql",
                    "-X",
                    "-v",
                    "ON_ERROR_STOP=1",
                    "-U",
                    "lightdesk",
                    "-d",
                    &name,
                    "-c",
                    quarantine,
                ])
            });
        if let Err(e) = result {
            self.run(&["dropdb", "-U", "lightdesk", &name])?;
            return Err(e);
        }
        Ok(name)
    }
}

fn create(path: &Path) -> Result<File> {
    Ok(OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?)
}
fn private(path: &Path, dir: bool) -> Result<()> {
    let meta = path.symlink_metadata()?;
    ensure!(
        (if dir { meta.is_dir() } else { meta.is_file() })
            && meta.permissions().mode() & 0o077 == 0,
        "private backup permissions required"
    );
    Ok(())
}
fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_digit())
}
fn checksum(dump: &mut File) -> Result<String> {
    let mut hash = Context::new(&SHA256);
    let mut block = [0; 65536];
    loop {
        let n = dump.read(&mut block)?;
        if n == 0 {
            break;
        }
        hash.update(&block[..n]);
    }
    Ok(hash
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
fn root() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").ok_or_else(|| anyhow::anyhow!("missing home"))?;
    let path = PathBuf::from(home).join(".local/share/lightdesk/backups");
    ensure!(path.is_absolute(), "absolute home required");
    Ok(path)
}

pub(super) fn latest() -> Option<DateTime<Utc>> {
    let root = root().ok()?;
    private(&root, true).ok()?;
    fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let id = entry.file_name().into_string().ok()?;
            if !valid_id(&id) {
                return None;
            }
            private(&entry.path(), true).ok()?;
            private(&entry.path().join("database.dump"), false).ok()?;
            private(&entry.path().join("sha256"), false).ok()?;
            DateTime::from_timestamp_micros(id.parse().ok()?)
        })
        .max()
}

pub(crate) fn run(restore: Option<&str>) -> Result<()> {
    let pg = Postgres::local("lightdesk-db-1".into())?;
    if let Some(id) = restore {
        println!("Recovery database {}", pg.restore(&root()?, id)?);
    } else {
        println!("Backup id {}", pg.backup(&root()?, "lightdesk")?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backup_drill() {
        let Ok(container) = std::env::var("LIGHTDESK_TEST_BACKUP_CONTAINER") else {
            return;
        };
        let pg = Postgres::local(container).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("backups");
        let db = format!("lightdesk_drill_{}", Utc::now().timestamp_micros());
        pg.run(&["createdb", "-U", "lightdesk", &db]).unwrap();
        let sql = |db: &str, cmd: &str| {
            pg.run(&[
                "psql",
                "-X",
                "-U",
                "lightdesk",
                "-d",
                db,
                "-v",
                "ON_ERROR_STOP=1",
                "-c",
                cmd,
            ])
        };
        let drill = || -> Result<()> {
            sql(&db, include_str!("../schema.sql"))?;
            sql(&db,"INSERT INTO profile(account_id) VALUES('999');
              UPDATE instagram SET scheduled=true;
              INSERT INTO youtube(channel,credential) VALUES ('private','fake');
              INSERT INTO youtube_links(channel,video,media_id) VALUES ('private','test','123');
              INSERT INTO youtube_rejections(channel,video,media_id) VALUES ('private','test','456');
              INSERT INTO youtube_observations(video,observed_at,published_at,views) VALUES ('test',now(),now(),42);
              INSERT INTO youtube_history(channel) VALUES ('private');
              INSERT INTO youtube_uploads(channel,video,scan) VALUES ('private','test',1);
              INSERT INTO youtube_history_jobs(channel,section,video) VALUES ('private','catalog','test');
              INSERT INTO weekly_plans(library,monday,trips,draft) VALUES('test','2026-01-05','{1}','{}');
              INSERT INTO publication_jobs(library,monday,day,trips,approval,local_time,due,next_run,phase)
              SELECT 'test','2026-01-05',0,'{1}',p,'test',now(),now(),p FROM unnest(ARRAY['queued','sending','processing']) p")?;
            let id = pg.backup(&root, &db)?;
            let recovered = pg.restore(&root, &id)?;
            let checked = sql(
                &recovered,
                "SELECT 1 / (EXISTS(SELECT FROM profile WHERE account_id='999')
              AND EXISTS(SELECT FROM instagram WHERE publishing_paused AND disabled AND NOT scheduled)
              AND NOT EXISTS(SELECT FROM youtube) AND NOT EXISTS(SELECT FROM youtube_links)
              AND NOT EXISTS(SELECT FROM youtube_rejections) AND NOT EXISTS(SELECT FROM youtube_observations)
              AND NOT EXISTS(SELECT FROM youtube_history) AND NOT EXISTS(SELECT FROM youtube_uploads)
              AND NOT EXISTS(SELECT FROM youtube_history_jobs)
              AND (SELECT count(*) FROM publication_jobs WHERE phase='cancelled')=2
              AND (SELECT count(*) FROM publication_jobs WHERE phase='uncertain')=1)::int",
            );
            pg.run(&["dropdb", "-U", "lightdesk", &recovered])?;
            checked?;
            sql(&db, "SELECT 1/scheduled::int FROM instagram")?;
            fs::write(root.join(&id).join("database.dump"), b"corrupt")?;
            ensure!(pg.restore(&root, &id).is_err());
            ensure!(pg.restore(&root, "../other").is_err());
            Ok(())
        };
        let result = drill();
        pg.run(&["dropdb", "-U", "lightdesk", &db]).unwrap();
        result.unwrap();
    }
}
