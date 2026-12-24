use crate::vcs::*;
use anyhow::{Context, Result, bail, ensure};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::Stdio,
    sync::Arc,
};

const LIMIT: usize = 1 << 20;
#[derive(Clone, Default)]
pub struct Content {
    pub text: Arc<str>,
    pub hash: [u8; 32],
    pub note: &'static str,
}
impl Content {
    pub fn new(raw: Vec<u8>) -> Self {
        let hash = Sha256::digest(&raw).into();
        let (note, text) = if raw.len() > LIMIT {
            ("Over 1 MiB", String::new())
        } else if raw.contains(&0) {
            ("Binary file", String::new())
        } else if let Ok(s) = String::from_utf8(raw) {
            ("", s)
        } else {
            ("Non-UTF-8", String::new())
        };
        Self {
            text: Arc::from(text),
            hash,
            note,
        }
    }
}
#[derive(Default, Clone)]
pub struct Change {
    pub repo: String,
    pub path: String,
    pub old_path: String,
    pub status: String,
    pub old: Content,
    pub new: Content,
    pub mode: String,
}
impl Change {
    pub fn key(&self) -> Vec<u8> {
        let mut h = Sha256::new();
        for s in [
            &self.repo,
            &self.path,
            &self.old_path,
            &self.status,
            &self.mode,
        ] {
            h.update(s);
            h.update([0]);
        }
        h.update(self.old.hash);
        h.update(self.new.hash);
        h.finalize().to_vec()
    }
    pub fn note(&self) -> &str {
        if self.old.note.is_empty() {
            self.new.note
        } else {
            self.old.note
        }
    }
}
struct Entry {
    path: String,
    from: String,
    oid: String,
    kind: String,
    mode: String,
}
fn list(r: &Repo) -> Result<Vec<Entry>> {
    let mut rows = vec![];
    let raw = bytes(
        &r.path,
        &[
            "diff",
            "--raw",
            "--no-abbrev",
            "--no-ext-diff",
            "--no-textconv",
            "-M",
            "-z",
            &r.base,
            "--",
        ],
    )?;
    let mut fields = std::str::from_utf8(&raw)?.split_terminator('\0');
    while let Some(info) = fields.next() {
        let bits = info
            .trim_start_matches(':')
            .split_whitespace()
            .collect::<Vec<_>>();
        ensure!(bits.len() == 5, "Unexpected Git record");
        let kind = &bits[4][..1];
        ensure!(
            matches!(kind, "A" | "M" | "D" | "R" | "T" | "C"),
            "Resolve conflicts before capture"
        );
        let from = fields.next().context("Missing Git path")?;
        let path = if matches!(kind, "R" | "C") {
            fields.next().context("Missing new name")?
        } else {
            from
        };
        rows.push(Entry {
            path: path.into(),
            from: from.into(),
            oid: if bits[0] == "000000" || bits[0] == "160000" {
                String::new()
            } else {
                bits[2].into()
            },
            kind: kind.into(),
            mode: format!("{} {}", bits[0], bits[1]),
        });
    }
    let other = bytes(
        &r.path,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )?;
    for path in std::str::from_utf8(&other)?.split_terminator('\0') {
        rows.push(Entry {
            path: path.into(),
            from: path.into(),
            oid: String::new(),
            kind: "A".into(),
            mode: "000000 100644".into(),
        });
    }
    rows.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    // An agent can unstage a new file between diff and ls-files.
    ensure!(
        !rows.windows(2).any(|pair| pair[0].path == pair[1].path),
        "Git index changed during capture"
    );
    Ok(rows)
}
fn old_contents(repo: &Path, rows: &[Entry]) -> Result<HashMap<String, Content>> {
    let keys = rows
        .iter()
        .map(|e| e.oid.as_str())
        .filter(|k| !k.is_empty())
        .collect::<HashSet<_>>();
    ensure!(
        keys.iter()
            .all(|k| k.bytes().all(|n| n.is_ascii_hexdigit())),
        "Invalid blob id"
    );
    let mut map = HashMap::new();
    if keys.is_empty() {
        return Ok(map);
    }
    let mut proc = command(repo)
        .args(["cat-file", "--batch", "--buffer"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = proc.stdin.take().unwrap();
    let mut output = BufReader::new(proc.stdout.take().unwrap());
    let query = keys.iter().map(|s| format!("{s}\n")).collect::<String>();
    let writer = std::thread::spawn(move || input.write_all(query.as_bytes()));
    let result = (|| -> Result<()> {
        for _ in 0..keys.len() {
            let mut header = String::new();
            output.read_line(&mut header)?;
            let f = header.split_whitespace().collect::<Vec<_>>();
            ensure!(
                f.len() == 3 && f[1] == "blob" && keys.contains(f[0]),
                "Cannot read Git blob"
            );
            let size: usize = f[2].parse()?;
            let content = if size > LIMIT {
                let n =
                    std::io::copy(&mut output.by_ref().take(size as u64), &mut std::io::sink())?;
                ensure!(n == size as u64, "Short Git read");
                Content {
                    note: "Over 1 MiB",
                    hash: Sha256::digest(f[0]).into(),
                    ..Default::default()
                }
            } else {
                let mut buf = vec![0; size];
                output.read_exact(&mut buf)?;
                Content::new(buf)
            };
            let mut end = [0];
            output.read_exact(&mut end)?;
            ensure!(end == [10], "Malformed Git response");
            map.insert(f[0].to_owned(), content);
        }
        Ok(())
    })();
    drop(output);
    let status = proc.wait()?;
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("Git read stopped"))??;
    result?;
    ensure!(status.success(), "Could not read base objects");
    Ok(map)
}
fn working(repo: &Path, e: &Entry, active: bool) -> Result<Content> {
    if e.kind == "D" {
        return Ok(Content::default());
    }
    let rel = Path::new(&e.path);
    let parent = rel.parent().context("Invalid path")?;
    if !parent.as_os_str().is_empty() {
        safe_child(repo, &parent.to_string_lossy())?;
    }
    let path = repo.join(rel.file_name().context("Invalid filename")?);
    let path = if parent.as_os_str().is_empty() {
        path
    } else {
        repo.join(rel)
    };
    let meta = path.symlink_metadata()?;
    if meta.is_symlink() {
        return Ok(Content::new(
            fs::read_link(&path)?.to_string_lossy().as_bytes().to_vec(),
        ));
    }
    ensure!(!linked(&path), "Cannot capture a linked file");
    if meta.is_dir() {
        return Ok(Content {
            note: "Submodule",
            hash: Sha256::digest(git(&path, &["rev-parse", "HEAD"])?).into(),
            ..Default::default()
        });
    }
    ensure!(meta.is_file(), "Expected regular file");
    let mut file = fs::File::open(&path)?;
    let content = if meta.len() > LIMIT as u64 {
        let mut hash = Sha256::new();
        std::io::copy(&mut file, &mut hash)?;
        Content {
            note: "Over 1 MiB",
            hash: hash.finalize().into(),
            ..Default::default()
        }
    } else {
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        (&mut file).take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= LIMIT, "File grew during capture");
        Content::new(bytes)
    };
    if active {
        let after = file.metadata()?;
        ensure!(
            meta.len() == after.len() && meta.modified().ok() == after.modified().ok(),
            "{} changed during capture",
            e.path
        );
    }
    Ok(content)
}
fn capture_repo(r: &Repo, active: bool) -> Result<Vec<Change>> {
    verify(r)?;
    let head = git(&r.path, &["rev-parse", "HEAD"])?;
    let rows = list(r)?;
    let (old, fresh) = rayon::join(
        || old_contents(&r.path, &rows),
        || {
            rows.par_iter()
                .map(|e| working(&r.path, e, active))
                .collect::<Result<Vec<_>>>()
        },
    );
    let old = old?;
    let fresh = fresh?;
    ensure!(
        git(&r.path, &["rev-parse", "HEAD"])? == head,
        "HEAD moved during capture"
    );
    Ok(rows
        .into_iter()
        .zip(fresh)
        .map(|(e, new)| Change {
            repo: r.name.clone(),
            old_path: e.from,
            path: e.path,
            status: e.kind,
            new,
            mode: e.mode,
            old: old.get(&e.oid).cloned().unwrap_or_default(),
        })
        .collect())
}
pub fn capture(repos: &[Repo]) -> Result<Vec<Change>> {
    snapshot(repos, false)
}
pub(crate) fn snapshot(repos: &[Repo], active: bool) -> Result<Vec<Change>> {
    if !active && repos.is_empty() {
        bail!("No worktrees yet. Send instructions to an agent first.")
    }
    let mut files: Vec<_> = repos
        .par_iter()
        .map(|repo| {
            // A save, rename or commit can race the Git scan. Retry only
            // this repository once, without pausing any agents.
            match capture_repo(repo, active) {
                Err(_) if active => capture_repo(repo, active)
                    .with_context(|| format!("Could not snapshot {}. Try refreshing.", repo.name)),
                result => result,
            }
        })
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect();
    // An empty diff after a refresh retires the last file's comments.
    // Only join unambiguous moves. Preserve both original entries when contents repeat.
    let mut deleted = HashMap::new();
    let mut added = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        let (map, c) = match f.status.as_str() {
            "A" => (&mut added, &f.new),
            "D" => (&mut deleted, &f.old),
            _ => continue,
        };
        if !c.text.is_empty() {
            map.entry(c.hash)
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
    }
    let mut moved = HashSet::new();
    for (hash, idx) in added {
        if let (Some(i), Some(&Some(j))) = (idx, deleted.get(&hash)) {
            let src = &files[j];
            let from = format!("{}/{}", src.repo, src.path);
            files[i].old = src.old.clone();
            files[i].old_path = from;
            files[i].status = "R".into();
            moved.insert(j);
        }
    }
    Ok(files
        .into_iter()
        .enumerate()
        .filter_map(|(i, v)| (!moved.contains(&i)).then_some(v))
        .collect())
}
#[cfg(any(test, feature = "fixtures"))]
pub fn sample() -> Vec<Change> {
    ["checkout-web/src/checkout.ts","checkout-web/tests/checkout.test.ts","payments-api/payments/charge.py","payments-api/tests/test_charge.py","order-worker/src/dispatch.rs"].iter().enumerate().map(|(i,file)|{
        let (repo,path)=file.split_once('/').unwrap();
        let(before,after)=match i{
            0=>("return charge(cart.total);","const key = cart.paymentKey;\nreturn charge(cart.total, key);"),
            2=>("    return gateway.charge(amount)","    if existing := find_charge(key):\n        return existing\n    return gateway.charge(amount, key)"),
            4=>("    queue.send(order)?;","    queue.send_once(order.id, order)?;"),
            _=>("assert total == 1","assert retries == 1\nassert total == 1")
        };
        let prefix=(1..61).map(|n|format!("{} context line {n}\n",if path.ends_with(".py"){"#"}else{"//"})).collect::<String>();
        let old=Content::new(format!("{prefix}{before}\n{prefix}").into_bytes());let new=Content::new(format!("{prefix}{after}\n{prefix}").into_bytes());
        Change{repo:repo.into(),path:path.into(),old_path:path.into(),status:"M".into(),old,new,mode:String::new()}
    }).collect()
}
