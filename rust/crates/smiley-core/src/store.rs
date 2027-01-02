// nafs-aql: Phase 49. Conversations' caches on disk, so a restart or a full memory does not read a long prompt again
// (the idea is Strata's session checkpoints and LiteRT-LM's `checkpoint_file.h`; the format and the code are ours).
//! A directory of saved KV caches, one file each.
//!
//! A file is written to a temporary name and renamed, so it is whole or absent. It names the model it came from, the
//! cache's shape and the tokens it holds, and carries a checksum for the header and for each layer. Whatever does not
//! match is deleted and never used: a wrong cache would not fail, it would answer another conversation.
//!
//! ```text
//!   magic 8 · header length u32 · header · crc32c(header) u32 · then per layer: K, V, int8 scales · crc32c u32
//! ```

use crate::kv::{KvCache, KvPrec};
use crate::lbq::crc32c;
use crate::prefix::common_prefix;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};

const MAGIC: &[u8; 8] = b"NAFSKV01";
/// Shorter conversations are read again faster than they are worth keeping.
pub const MIN_TOKENS: usize = 256;
/// The header is the shape and the tokens; a model's context bounds it far below this.
const MAX_HEADER: usize = 64 << 20;
/// Caches that may wait for the writer. Each holds its memory until it is written, so a slow disk must not collect them.
const MAX_WAITING: usize = 8;

/// What a cache must share with the model that wants to use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// The model file: its size, and checksums of its header and of pieces taken evenly through its weights.
    pub model: [u64; 3],
    pub prec: KvPrec,
    pub rotated: bool,
    pub n_layer: u32,
    pub n_kv_head: u32,
    pub head_dim: u32,
}

impl Identity {
    /// The identity of caches shaped like `like` and computed by the model file `bytes`.
    pub fn of(bytes: &[u8], like: &KvCache) -> Identity {
        const PIECE: usize = 4096;
        const PIECES: usize = 256;
        let head = crc32c(&bytes[..bytes.len().min(1 << 20)]);
        let step = (bytes.len() / PIECES).max(PIECE);
        let mut sums = Vec::with_capacity(PIECES * 4);
        for at in (0..bytes.len()).step_by(step) {
            sums.extend_from_slice(&crc32c(&bytes[at..bytes.len().min(at + PIECE)]).to_le_bytes());
        }
        let (n_layer, n_kv_head, head_dim) = like.shape();
        Identity {
            model: [bytes.len() as u64, head as u64, crc32c(&sums) as u64],
            prec: like.prec(),
            rotated: like.rotated(),
            n_layer: n_layer as u32,
            n_kv_head: n_kv_head as u32,
            head_dim: head_dim as u32,
        }
    }

    fn write(&self, h: &mut Vec<u8>) {
        for v in self.model {
            h.extend_from_slice(&v.to_le_bytes());
        }
        h.extend_from_slice(&[(self.prec == KvPrec::I8) as u8, self.rotated as u8]);
        for v in [self.n_layer, self.n_kv_head, self.head_dim] {
            h.extend_from_slice(&v.to_le_bytes());
        }
    }
}

/// One saved conversation, as the index knows it.
#[derive(Debug, Clone)]
struct Saved {
    path: PathBuf,
    tokens: Vec<u32>,
    bytes: u64,
    used: std::time::SystemTime,
}

struct Job {
    tokens: Vec<u32>,
    cache: KvCache,
    /// The conversation it belongs to, as its owner names it (0: unnamed).
    tag: u64,
}

enum Msg {
    Write(Box<Job>),
    /// Answer when everything sent before this has been written.
    Sync(mpsc::Sender<()>),
}

#[derive(Default)]
struct Shared {
    saved: Vec<Saved>,
    /// Tags whose chats were deleted while a write for them might still be queued.
    dropped: Vec<u64>,
    written: u64,
    refused: u64,
    waiting: usize,
}

/// Totals for the server's report.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiskStats {
    pub files: usize,
    pub bytes: u64,
    pub budget: u64,
    pub written: u64,
    pub restored: u64,
    pub positions_restored: u64,
    /// Files that did not match and were deleted, and writes refused (disk nearly full, or an error).
    pub rejected: u64,
    pub refused: u64,
}

pub struct DiskStore {
    dir: PathBuf,
    id: Identity,
    budget: u64,
    shared: Arc<Mutex<Shared>>,
    tx: mpsc::Sender<Msg>,
    restored: u64,
    positions_restored: u64,
    rejected: u64,
}

fn lock(s: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

impl DiskStore {
    /// Open `dir` (made if missing, readable by its owner only), index the files that belong to this model and start
    /// the writer. `room` says whether the disk has room for that many more bytes.
    pub fn open(
        dir: &Path,
        id: Identity,
        budget: u64,
        room: impl Fn(u64) -> bool + Send + 'static,
    ) -> std::io::Result<DiskStore> {
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        let (mut saved, mut rejected) = (Vec::new(), 0);
        for e in fs::read_dir(dir)?.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".kv.tmp") {
                let _ = fs::remove_file(&path); // a write that was cut off
                continue;
            }
            if !name.ends_with(".kv") {
                continue;
            }
            match fs::File::open(&path).and_then(|mut f| read_header(&mut f)) {
                // Another model's files are not ours to judge: that model may be served again.
                Ok(h) if h.id != id.bytes() => {}
                Ok(h) => saved.push(Saved {
                    bytes: e.metadata().map_or(0, |m| m.len()),
                    used: e
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::UNIX_EPOCH),
                    path,
                    tokens: h.tokens,
                }),
                Err(_) => {
                    let _ = fs::remove_file(&path);
                    rejected += 1;
                }
            }
        }
        let shared = Arc::new(Mutex::new(Shared {
            saved,
            ..Shared::default()
        }));
        let (tx, rx) = mpsc::channel::<Msg>();
        {
            let (shared, dir, id) = (shared.clone(), dir.to_path_buf(), id.clone());
            std::thread::Builder::new()
                .name("kv-writer".into())
                .spawn(move || {
                    for (n, m) in rx.iter().enumerate() {
                        match m {
                            Msg::Write(j) => {
                                write_one(&dir, &id, budget, &shared, &room, *j, n);
                                lock(&shared).waiting -= 1;
                            }
                            Msg::Sync(done) => {
                                let _ = done.send(());
                            }
                        }
                    }
                })?;
        }
        Ok(DiskStore {
            dir: dir.to_path_buf(),
            id,
            budget,
            shared,
            tx,
            restored: 0,
            positions_restored: 0,
            rejected,
        })
    }

    /// Hand a cache to the writer. It returns at once; the cache's memory is freed when it has been written.
    pub fn save(&self, tokens: Vec<u32>, cache: KvCache, tag: u64) {
        if tokens.len() < MIN_TOKENS || tokens.len() != cache.filled() {
            return;
        }
        {
            let mut s = lock(&self.shared);
            if s.waiting >= MAX_WAITING {
                s.refused += 1;
                return;
            }
            s.waiting += 1;
        }
        let job = Job { tokens, cache, tag };
        let _ = self.tx.send(Msg::Write(Box::new(job)));
    }

    /// Wait until everything handed over so far is on disk, at most `limit`.
    pub fn sync(&self, limit: std::time::Duration) -> bool {
        let (tx, rx) = mpsc::channel();
        self.tx.send(Msg::Sync(tx)).is_ok() && rx.recv_timeout(limit).is_ok()
    }

    /// The longest beginning of `prompt`, up to `limit` tokens, that a saved conversation holds.
    pub fn longest(&self, prompt: &[u32], limit: usize) -> usize {
        lock(&self.shared)
            .saved
            .iter()
            .map(|s| common_prefix(&s.tokens, prompt).min(limit))
            .max()
            .unwrap_or(0)
    }

    /// Fill `into` with the longest saved beginning of `prompt`; the number of positions it now holds. A file that
    /// fails a check is deleted and the next best is tried.
    pub fn load(&mut self, prompt: &[u32], limit: usize, into: &mut KvCache) -> usize {
        loop {
            let best = lock(&self.shared)
                .saved
                .iter()
                .map(|s| (common_prefix(&s.tokens, prompt).min(limit), s.path.clone()))
                .max_by_key(|b| b.0)
                .filter(|b| b.0 >= MIN_TOKENS);
            let Some((n, path)) = best else { return 0 };
            match read_into(&path, &self.id, n, into) {
                Ok(()) => {
                    self.restored += 1;
                    self.positions_restored += n as u64;
                    let now = std::time::SystemTime::now();
                    for s in &mut lock(&self.shared).saved {
                        if s.path == path {
                            s.used = now;
                        }
                    }
                    // So that the order survives a restart; failing to note it costs nothing.
                    let _ = fs::File::open(&path).and_then(|f| f.set_modified(now));
                    return n;
                }
                Err(_) => {
                    into.truncate(0);
                    self.rejected += 1;
                    let _ = fs::remove_file(&path);
                    lock(&self.shared).saved.retain(|s| s.path != path);
                }
            }
        }
    }

    /// Delete the files of one conversation (`Some`) or of all of them, whatever model wrote them; how many went.
    pub fn clear(&self, tag: Option<u64>) -> usize {
        // Writes already queued are finished first, so none of them appears after the deletion.
        let synced = self.sync(std::time::Duration::from_secs(20));
        let mut s = lock(&self.shared);
        if let (false, Some(t)) = (synced, tag) {
            s.dropped.push(t);
        }
        let mut gone = 0;
        for e in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "kv") {
                continue;
            }
            let ours = match tag {
                None => true,
                Some(t) => fs::File::open(&path)
                    .and_then(|mut f| read_header(&mut f))
                    .is_ok_and(|h| h.tag == t),
            };
            if ours && fs::remove_file(&path).is_ok() {
                gone += 1;
                s.saved.retain(|x| x.path != path);
            }
        }
        gone
    }

    pub fn stats(&self) -> DiskStats {
        let s = lock(&self.shared);
        DiskStats {
            files: s.saved.len(),
            bytes: s.saved.iter().map(|x| x.bytes).sum(),
            budget: self.budget,
            written: s.written,
            restored: self.restored,
            positions_restored: self.positions_restored,
            rejected: self.rejected,
            refused: s.refused,
        }
    }
}

impl Identity {
    fn bytes(&self) -> Vec<u8> {
        let mut h = Vec::new();
        self.write(&mut h);
        h
    }
}

struct Header {
    id: Vec<u8>,
    tag: u64,
    tokens: Vec<u32>,
}

const ID_BYTES: usize = 3 * 8 + 2 + 3 * 4;

fn bad(why: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, why)
}

fn read_header(f: &mut impl Read) -> std::io::Result<Header> {
    let mut b = [0u8; 12];
    f.read_exact(&mut b)?;
    let n = u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
    if &b[..8] != MAGIC || !(ID_BYTES + 8..=MAX_HEADER).contains(&n) || (n - ID_BYTES) % 4 != 0 {
        return Err(bad("not a saved conversation"));
    }
    // Read through `take`, so a header that lies about its length cannot ask for memory the file does not fill.
    let mut h = Vec::new();
    f.by_ref().take(n as u64 + 4).read_to_end(&mut h)?;
    if h.len() != n + 4 || crc32c(&h[..n]).to_le_bytes() != h[n..] {
        return Err(bad("damaged header"));
    }
    Ok(Header {
        id: h[..ID_BYTES].to_vec(),
        tag: u64::from_le_bytes(h[ID_BYTES..ID_BYTES + 8].try_into().unwrap()),
        tokens: h[ID_BYTES + 8..n]
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect(),
    })
}

fn read_into(path: &Path, id: &Identity, n: usize, into: &mut KvCache) -> std::io::Result<()> {
    let mut f = fs::File::open(path)?;
    let h = read_header(&mut f)?;
    if h.id != id.bytes() || n > h.tokens.len() {
        return Err(bad("another model's conversation"));
    }
    let mut buf = vec![0u8; into.layer_bytes(h.tokens.len()) + 4];
    for layer in 0..id.n_layer as usize {
        f.read_exact(&mut buf)?;
        let (data, sum) = buf.split_at(buf.len() - 4);
        if crc32c(data).to_le_bytes() != *sum {
            return Err(bad("damaged layer"));
        }
        into.import_layer(layer, data, h.tokens.len(), n);
    }
    into.advance(n);
    Ok(())
}

fn write_file(path: &Path, id: &Identity, j: &Job) -> std::io::Result<u64> {
    let mut h = id.bytes();
    h.extend_from_slice(&j.tag.to_le_bytes());
    for t in &j.tokens {
        h.extend_from_slice(&t.to_le_bytes());
    }
    let mut open = fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    let mut f = open.open(path)?;
    f.write_all(MAGIC)?;
    f.write_all(&(h.len() as u32).to_le_bytes())?;
    f.write_all(&h)?;
    f.write_all(&crc32c(&h).to_le_bytes())?;
    let mut total = (16 + h.len()) as u64;
    let mut buf = Vec::new();
    for layer in 0..id.n_layer as usize {
        buf.clear();
        j.cache.export_layer(layer, j.tokens.len(), &mut buf);
        let sum = crc32c(&buf);
        buf.extend_from_slice(&sum.to_le_bytes());
        f.write_all(&buf)?;
        total += buf.len() as u64;
    }
    Ok(total)
}

fn write_one(
    dir: &Path,
    id: &Identity,
    budget: u64,
    shared: &Mutex<Shared>,
    room: &impl Fn(u64) -> bool,
    j: Job,
    n: usize,
) {
    let size = (j.cache.layer_bytes(j.tokens.len()) * id.n_layer as usize) as u64;
    {
        let mut s = lock(shared);
        let held = s
            .saved
            .iter()
            .any(|x| common_prefix(&x.tokens, &j.tokens) == j.tokens.len());
        if held || (j.tag != 0 && s.dropped.contains(&j.tag)) {
            return;
        }
        if size > budget || !room(size) {
            s.refused += 1;
            return;
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_micros());
    let name = format!("{stamp:x}-{}-{n}.kv", std::process::id());
    let (tmp, path) = (dir.join(format!("{name}.tmp")), dir.join(name));
    match write_file(&tmp, id, &j).and_then(|b| fs::rename(&tmp, &path).map(|()| b)) {
        Err(_) => {
            let _ = fs::remove_file(&tmp);
            lock(shared).refused += 1;
        }
        Ok(bytes) => {
            let mut s = lock(shared);
            s.written += 1;
            let mut gone: Vec<PathBuf> = Vec::new();
            // An older save of the same conversation is the beginning of this one.
            s.saved.retain(|x| {
                let old = common_prefix(&x.tokens, &j.tokens) == x.tokens.len();
                if old {
                    gone.push(x.path.clone());
                }
                !old
            });
            s.saved.push(Saved {
                path: path.clone(),
                tokens: j.tokens,
                bytes,
                used: std::time::SystemTime::now(),
            });
            while s.saved.iter().map(|x| x.bytes).sum::<u64>() > budget {
                let oldest = (0..s.saved.len())
                    .filter(|&i| s.saved[i].path != path)
                    .min_by_key(|&i| s.saved[i].used);
                let Some(i) = oldest else { break };
                gone.push(s.saved.swap_remove(i).path);
            }
            for p in gone {
                let _ = fs::remove_file(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const N: usize = 300;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nafs-kv-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn filled(prec: KvPrec, salt: usize, ctx: usize) -> KvCache {
        let mut kv = KvCache::new(prec, 3, 2, 16, ctx);
        for p in 0..N {
            for l in 0..3 {
                for h in 0..2 {
                    let f = |k: usize| -> Vec<f32> {
                        (0..16)
                            .map(|i| ((p * 7 + l * 5 + h * 3 + i + k + salt) % 97) as f32 - 48.0)
                            .collect()
                    };
                    kv.put(l, h, p, &f(0), &f(50));
                }
            }
        }
        kv.advance(N);
        kv
    }

    fn toks(salt: u32) -> Vec<u32> {
        (0..N as u32).map(|i| i * 3 + salt).collect()
    }

    fn open(d: &Path, prec: KvPrec, model: &[u8], budget: u64) -> DiskStore {
        let id = Identity::of(model, &KvCache::new(prec, 3, 2, 16, 8));
        DiskStore::open(d, id, budget, |_| true).unwrap()
    }

    fn same(a: &KvCache, b: &KvCache, n: usize) {
        for l in 0..3 {
            for h in 0..2 {
                for k in [true, false] {
                    let (mut x, mut y) = (vec![0.0; n * 16], vec![0.0; n * 16]);
                    a.decode_block(k, l, h, 0, n, &mut x);
                    b.decode_block(k, l, h, 0, n, &mut y);
                    assert_eq!(x, y);
                }
            }
        }
    }

    #[test]
    fn a_saved_conversation_comes_back_after_a_restart() {
        for prec in [KvPrec::F16, KvPrec::I8] {
            let d = dir(&format!("back-{}", prec.label()));
            let kv = filled(prec, 0, 400);
            let s = open(&d, prec, b"model", 1 << 30);
            s.save(toks(0), filled(prec, 0, 400), 7);
            assert!(s.sync(Duration::from_secs(10)));
            drop(s);
            let mut s = open(&d, prec, b"model", 1 << 30);
            assert_eq!(s.stats().files, 1);
            let mut prompt = toks(0)[..290].to_vec();
            prompt.extend([9, 9, 9]);
            let mut into = KvCache::new(prec, 3, 2, 16, 512);
            assert_eq!(s.load(&prompt, prompt.len() - 1, &mut into), 290);
            assert_eq!(into.filled(), 290);
            same(&kv, &into, 290);
            // Another model, and another precision, see nothing and delete nothing.
            assert_eq!(open(&d, prec, b"other", 1 << 30).stats().files, 0);
            assert_eq!(open(&d, prec, b"model", 1 << 30).stats().files, 1);
            assert_eq!(s.clear(Some(8)), 0);
            assert_eq!(s.clear(Some(7)), 1);
            assert_eq!(s.load(&prompt, 200, &mut into), 0);
            fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn a_damaged_or_cut_file_is_deleted_and_not_used() {
        let d = dir("damage");
        let s = open(&d, KvPrec::F16, b"model", 1 << 30);
        s.save(toks(0), filled(KvPrec::F16, 0, 400), 0);
        assert!(s.sync(Duration::from_secs(10)));
        drop(s);
        let path = fs::read_dir(&d).unwrap().next().unwrap().unwrap().path();
        let good = fs::read(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let mut cases: Vec<Vec<u8>> = [3, 9, 20, 200, 2000, good.len() - 2]
            .iter()
            .map(|&at| {
                let mut b = good.clone();
                b[at] ^= 0x40;
                b
            })
            .collect();
        cases.extend([0, 5, 30, 1500, good.len() - 1].map(|n| good[..n].to_vec()));
        for b in cases {
            fs::write(&path, &b).unwrap();
            let mut s = open(&d, KvPrec::F16, b"model", 1 << 30);
            let mut into = KvCache::new(KvPrec::F16, 3, 2, 16, 512);
            assert_eq!(s.load(&toks(0), N - 1, &mut into), 0);
            assert_eq!(into.filled(), 0);
            assert!(!path.exists());
            assert_eq!(s.stats().rejected, 1);
        }
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_budget_holds_and_a_longer_save_replaces_its_beginning() {
        let d = dir("budget");
        let one = KvCache::new(KvPrec::F16, 3, 2, 16, N).layer_bytes(N) as u64 * 3 + 4096;
        let s = open(&d, KvPrec::F16, b"model", one * 2);
        for salt in [0, 1, 2] {
            s.save(toks(salt), filled(KvPrec::F16, salt as usize, 400), 0);
            assert!(s.sync(Duration::from_secs(10)));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(s.stats().files, 2);
        assert_eq!(s.longest(&toks(0), N), 0, "the oldest went");
        let mut short = filled(KvPrec::F16, 2, 400);
        short.truncate(280);
        s.save(toks(2)[..280].to_vec(), short, 0);
        assert!(s.sync(Duration::from_secs(10)));
        assert_eq!(s.stats().written, 3, "already held");
        // Nothing is written when the disk has no room, and small conversations are not worth a file.
        let id = Identity::of(b"model", &KvCache::new(KvPrec::F16, 3, 2, 16, 8));
        let full = DiskStore::open(&dir("full"), id, one * 2, |_| false).unwrap();
        full.save(toks(5), filled(KvPrec::F16, 5, 400), 0);
        assert!(full.sync(Duration::from_secs(10)));
        assert_eq!((full.stats().files, full.stats().refused), (0, 1));
        let _ = fs::remove_dir_all(dir("full"));
        fs::remove_dir_all(d).unwrap();
    }
}
