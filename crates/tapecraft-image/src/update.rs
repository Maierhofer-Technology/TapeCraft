//! Copy-on-write volume changes. A reviewed plan binds the canonical inputs
//! and both complete partition prefixes, never the wall clock or output path.
use super::*;
use records::{frame_size, record};
use std::collections::{BTreeMap, HashMap};
use std::time::{SystemTime, UNIX_EPOCH};
use unicode_normalization::UnicodeNormalization;

mod checkpoints;

#[derive(Debug, PartialEq)]
pub struct Options<'a> {
    pub comment: &'a str,
    pub placement: &'a str,
    pub incremental_interval: u64,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self {
            comment: "",
            placement: "data",
            incremental_interval: 0,
        }
    }
}

impl Options<'_> {
    fn check(&self, change: &Change) -> Result<()> {
        if change.lock().is_some() && (self != &Self::default() || !change.item_path.is_empty()) {
            return Err("An advisory lock change must be a separate transaction.".into());
        }
        if matches!(change.kind, "sync" | "recover") && self != &Self::default() {
            return Err("Sync and recovery preserve the existing indexes.".into());
        }
        if change.kind == "commit"
            && (self.comment.trim().is_empty() || !change.item_path.is_empty())
        {
            return Err("Commit needs a message and no item path.".into());
        }
        if self.comment.len() > 65_536
            || self.comment.contains('\r')
            || !unicode_normalization::is_nfc(self.comment)
        {
            return Err("Use an NFC comment up to 64 KiB with LF line breaks.".into());
        }
        if self.incremental_interval > 32
            || (self.incremental_interval != 0 && change.kind != "append")
        {
            return Err("Use interval 0, or 1 to 32 for LTFS 2.5 appends.".into());
        }
        match self.placement {
            "data" => Ok(()),
            "index" if matches!(change.kind, "append" | "add" | "replace") => Ok(()),
            _ => Err("Choose data placement, or index for append, add or replace.".into()),
        }
    }
}

pub struct Change<'a> {
    pub kind: &'a str,
    pub source: Option<&'a Path>,
    pub item_path: &'a str,
    pub new_path: &'a str,
}

impl Change<'_> {
    /// Translate an explicit Annex C.4 access to a proposal. None is a
    /// read, Some(bytes) a write. Reading the comment is passive and uses
    /// the browse projection instead. Never call this on stored xattrs.
    /// Applying any proposal still requires the ordinary reviewed plan.
    pub fn from_control<'a>(
        name: &str,
        write: Option<&'a [u8]>,
    ) -> Result<Option<(Change<'static>, Options<'a>)>> {
        let (kind, comment) = match (name, write) {
            ("ltfs.sync", _) => ("sync", ""),
            ("ltfs.commitMessage", Some(value)) => {
                ("commit", std::str::from_utf8(value).map_err(error)?)
            }
            _ => return Ok(None),
        };
        let change = Change {
            kind,
            source: None,
            item_path: "",
            new_path: "",
        };
        let options = Options {
            comment,
            ..Default::default()
        };
        options.check(&change)?;
        Ok(Some((change, options)))
    }

    fn lock(&self) -> Option<u32> {
        match self.kind {
            "unlock" => Some(0),
            "lock" => Some(1),
            "permlock" => Some(2),
            _ => None,
        }
    }
}

pub(super) fn creator() -> String {
    format!(
        "Maierhofer TapeCraft {} - {} - tapecraft",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS
    )
}

pub(super) fn uuid() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(error)?;
    bytes[6] = bytes[6] & 15 | 64;
    bytes[8] = bytes[8] & 63 | 128;
    let s = format!("{:032x}", u128::from_be_bytes(bytes));
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &s[..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..]
    ))
}

pub(super) fn timestamp() -> Result<String> {
    let dt = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(error)?;
    let t = dt.as_secs();
    let mut days = t / 86400;
    for year in 1970..=9999 {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let y = 365 + u64::from(leap);
        if days >= y {
            days -= y;
            continue;
        }
        for (m, len) in [31, y - 337, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
            .into_iter()
            .enumerate()
        {
            if days < len {
                return Ok(format!(
                    "{year:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:09}Z",
                    m + 1,
                    days + 1,
                    t / 3600 % 24,
                    t / 60 % 60,
                    t % 60,
                    dt.subsec_nanos()
                ));
            }
            days -= len;
        }
    }
    Err("Unsupported date.".into())
}

pub(super) fn portable(path: &str) -> Result<()> {
    if path.len() > 4096 || path.split('/').count() > 60 || !unicode_normalization::is_nfc(path) {
        return Err("Use a portable NFC path up to 60 components.".into());
    }
    for part in path.split('/') {
        archive::new_child(Path::new("root"), part.as_ref())?;
    }
    Ok(())
}
fn join(dir: &str, leaf: &str) -> String {
    if dir.is_empty() {
        leaf.into()
    } else {
        format!("{dir}/{leaf}")
    }
}

#[derive(PartialEq)]
struct Incoming {
    dirs: Vec<String>,
    files: Vec<(PathBuf, archive::Entry)>,
}
impl Incoming {
    fn gather(change: &Change) -> Result<Self> {
        let mut batch = Self {
            dirs: vec![],
            files: vec![],
        };
        let item = change.item_path;
        if change.lock().is_some()
            && change.source.is_none()
            && change.item_path.is_empty()
            && change.new_path.is_empty()
        {
            return Ok(batch);
        }
        if !matches!(change.kind, "create" | "commit") {
            portable(item)?;
        }
        if change.kind != "rename" && !change.new_path.is_empty() {
            return Err("Only rename takes a new path.".into());
        }
        match (change.kind,change.source) {
            ("append"|"create",Some(src))=>{
                let manifest=archive::tape::snapshot(src)?;
                if !item.is_empty(){batch.dirs.push(item.into());}
                for d in manifest.directories {batch.dirs.push(join(item,&d.nfc().collect::<String>()));}
                for mut f in manifest.files {
                    let path=src.join(&f.path);
                    f.path=join(item,&f.path.nfc().collect::<String>());
                    batch.files.push((path,f));
                }
            }
            ("add"|"replace",Some(src))=>{
                let mut file=regular(src)?;
                let bytes=file.metadata().map_err(error)?.len();
                if bytes>archive::tape::MAX_BYTES {return Err("File exceeds 10 TB.".into());}
                batch.files.push((src.to_owned(),archive::Entry{path:item.into(),bytes,sha256:digest(&mut file)?}));
            }
            ("delete"|"commit",None)=>{},
            ("rename",None)=>portable(change.new_path)?,
            _=>return Err("Use append with a folder, add or replace with a file, or rename or delete without a source.".into()),
        }
        Ok(batch)
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |p| p.0)
}

fn prepare(
    index: &mut Index,
    change: &Change,
    batch: &Incoming,
    dp: char,
    block: u64,
    start: u64,
) -> Result<u64> {
    if let Some(word) = change.lock() {
        let state = tapecraft_ltfs::coherency::protection::LockState::from_index(index);
        let lock = state
            .propose(word)
            .map_err(|_| "Cannot change this LTFS advisory lock.")?
            .ok_or("Advisory lock unchanged.")?;
        index.locked = lock.locked;
        index.permanently_locked = lock.permanently_locked;
        return Ok(start);
    }
    if index.locked || index.permanently_locked || index.entries.iter().any(|e| e.open_for_write) {
        return Err("Cannot update a locked volume or a tree with open files.".into());
    }
    let mut tree: BTreeMap<_, _> = index
        .entries
        .drain(..)
        .map(|e| (e.path.clone(), e))
        .collect();
    // §9.2.3 permits a zero sentinel after the contiguous range is
    // exhausted. Only then (or at u64::MAX) search for holes, once.
    let mut next = index.highest_uid;
    let needed = batch.dirs.len() + batch.files.len() + change.item_path.split('/').count();
    let assigned = (next == 0 || next.checked_add(needed as u64).is_none()).then(|| {
        tree.values()
            .map(|e| e.uid)
            .collect::<std::collections::HashSet<_>>()
    });
    let mut hole = 1u64;
    let mut alloc = || -> Result<u64> {
        if next == 0 || next == u64::MAX {
            next = 0;
            let used = assigned.as_ref().ok_or("LTFS file UID space exhausted.")?;
            loop {
                hole = hole
                    .checked_add(1)
                    .ok_or("LTFS file UID space exhausted.")?;
                if !used.contains(&hole) {
                    return Ok(hole);
                }
            }
        }
        next += 1;
        Ok(next)
    };
    let time = &index.update_time;
    let folder = |path: String, uid| Entry {
        path,
        uid,
        directory: true,
        ..Entry::default()
    };
    let item = change.item_path;
    if matches!(change.kind, "delete" | "rename" | "replace") {
        let old = tree.get(item).ok_or("No such LTFS item.")?;
        if change.kind == "replace" && (old.directory || old.symlink.is_some()) {
            return Err("Read-only item or invalid replacement.".into());
        }
        if tree.values().any(|e| {
            under(&e.path, item)
                && ((e.readonly && e.symlink.is_none())
                    || e.xattrs.iter().any(|a| a.key.contains("spannedFile")))
        }) {
            return Err("Cannot change a read-only or spanned item.".into());
        }
    } else if !item.is_empty() && tree.contains_key(item) {
        return Err("LTFS destination already exists.".into());
    }

    let touch_parent = |tree: &mut BTreeMap<String, Entry>, target: &str| -> Result<()> {
        let dir = tree.get_mut(parent(target)).ok_or("Missing LTFS parent.")?;
        if dir.readonly {
            return Err("Read-only LTFS parent.".into());
        }
        // §9.2.6 distinguishes directory membership from xattr or readonly changes.
        dir.modify_time.clone_from(time);
        Ok(())
    };
    for target in [item, change.new_path]
        .into_iter()
        .filter(|s| !s.is_empty() && change.kind != "replace")
    {
        let mut prefix = String::new();
        for part in parent(target).split('/').filter(|s| !s.is_empty()) {
            prefix = join(&prefix, part);
            if !tree.contains_key(&prefix) {
                if change.kind != "append" {
                    return Err("LTFS parent folder does not exist.".into());
                }
                touch_parent(&mut tree, &prefix)?;
                tree.insert(prefix.clone(), folder(prefix.clone(), alloc()?));
            }
            if !tree[&prefix].directory {
                return Err("LTFS path descends through a file.".into());
            }
        }
        touch_parent(&mut tree, target)?;
    }
    if change.kind == "delete" {
        tree.retain(|p, _| !under(p, item));
    } else if change.kind == "rename" {
        let to = change.new_path;
        if under(to, item) || tree.contains_key(to) {
            return Err("Invalid LTFS move or existing target.".into());
        }
        let moved = tree
            .keys()
            .filter(|p| under(p, item))
            .cloned()
            .collect::<Vec<_>>();
        for path in moved {
            let mut e = tree.remove(&path).unwrap();
            e.path = format!("{to}{}", &path[item.len()..]);
            tree.insert(e.path.clone(), e);
        }
    }
    for path in &batch.dirs {
        portable(path)?;
        if tree
            .insert(path.clone(), folder(path.clone(), alloc()?))
            .is_some()
        {
            return Err("LTFS folder collision.".into());
        }
    }
    let mut pos = start;
    for (_, f) in &batch.files {
        portable(&f.path)?;
        let mut e = if change.kind == "replace" {
            let mut old = tree.remove(&f.path).ok_or("Missing replacement target.")?;
            old.xattrs.retain(|a| !a.key.starts_with("ltfs.hash."));
            old.extents.clear();
            old.change_time.clone_from(time);
            old.modify_time.clone_from(time);
            old.backup_time.clone_from(time);
            old
        } else {
            Entry {
                path: f.path.clone(),
                uid: alloc()?,
                ..Entry::default()
            }
        };
        e.length = f.bytes;
        e.xattrs.push(Xattr {
            key: HASH.into(),
            value: f.sha256.as_bytes().to_vec(),
            binary: false,
        });
        if f.bytes > 0 {
            e.extents.push(Extent {
                start: Position {
                    partition: dp,
                    block: pos,
                },
                byte_count: f.bytes,
                ..Extent::default()
            });
            pos = pos
                .checked_add(f.bytes.div_ceil(block))
                .ok_or("Block address overflow.")?;
        }
        if tree.insert(e.path.clone(), e).is_some() {
            return Err("LTFS file collision.".into());
        }
    }
    index.entries = tree.into_values().collect();
    index.highest_uid = if next == 0 {
        0
    } else {
        index
            .entries
            .iter()
            .map(|e| e.uid)
            .max()
            .ok_or("Missing LTFS root.")?
    };
    unique_paths(index)?;
    Ok(pos)
}

pub(super) struct Prepared {
    xml: [Vec<u8>; 2],
    inputs: Incoming,
    payload_side: usize,
    checkpoints: Vec<Vec<u8>>,
    block: usize,
    prefixes: [String; 2],
    details: Value,
}

fn assemble(
    previous: Option<&mut Volume>,
    mut index: Index,
    change: &Change,
    options: &Options,
) -> Result<Prepared> {
    if options.incremental_interval != 0 && index.version != "2.5.0" {
        return Err("Incremental checkpoints require LTFS 2.5.0.".into());
    }
    let inputs = Incoming::gather(change)?;
    let previous_generation = index.generation - 1;
    let payload_side = usize::from(options.placement == "data");
    if payload_side == 0
        && let Some(policy) = &index.policy
    {
        for (_, file) in &inputs.files {
            let name = file
                .path
                .rsplit('/')
                .next()
                .ok_or("Missing LTFS file name.")?;
            if file.bytes > 0 && !policy.matches_file(name, file.bytes)? {
                return Err(
                    "Index placement conflicts with the LTFS policy. Choose data placement.".into(),
                );
            }
        }
    }
    let original = previous.as_ref().map(|vol| vol.root.clone());
    let mut prefixes = [String::new(), String::new()];
    let mut ends = [0u64; 2];
    let bridge = previous
        .as_ref()
        .filter(|v| options.incremental_interval != 0 && v.data_tip != previous_generation)
        .map(|v| v.head().clone());
    let mut budget = previous
        .as_ref()
        .map(|vol| vol.remaining)
        .unwrap_or_default();
    let mut xml_left = previous
        .as_ref()
        .map_or([2 * tapecraft_ltfs::MAX_INDEX_BYTES; 2], |vol| {
            [vol.parts[0].remaining_xml, vol.parts[1].remaining_xml]
        });
    let (a, b, ip, dp, block) = if let Some(vol) = previous {
        if !vol.consistent {
            return Err("Incomplete LTFS image. No updates allowed.".into());
        }
        let [i, d] = &mut vol.parts;
        ends = [i.end, d.end];
        prefixes = [i.prefix(&mut io::sink())?, d.prefix(&mut io::sink())?];
        (
            i.count(),
            d.count(),
            i.label.partition,
            d.label.partition,
            i.label.block_size,
        )
    } else {
        (4, 4, 'a', 'b', BLOCK as u64)
    };
    index.update_time = timestamp()?;
    index.creator = creator();
    index.comment = (!options.comment.is_empty()).then(|| options.comment.to_owned());
    let mut counts = [a, b];
    counts[payload_side] = prepare(
        &mut index,
        change,
        &inputs,
        [ip, dp][payload_side],
        block,
        counts[payload_side],
    )?;
    index.location = Position {
        partition: dp,
        block: counts[1] + 1,
    };
    let (checkpoints, incremental_count) = checkpoints::build(
        &mut index,
        &inputs,
        options.incremental_interval as usize,
        block,
        bridge,
        &mut budget,
    )?;
    let data = write_index(&index)?;
    index.previous = Some(index.location);
    index.previous_incremental = None;
    index.location = Position {
        partition: ip,
        block: counts[0] + 1,
    };
    let metadata = write_index(&index)?;
    let xml = [metadata, data];
    for i in [0, 1] {
        budget.charge(index.entries.len(), xml[i].len())?;
        let earlier = if i == 1 { checkpoints.as_slice() } else { &[] };
        for bytes in earlier.iter().chain([&xml[i]]) {
            counts[i] += 2 + (bytes.len() as u64).div_ceil(block);
            xml_left[i] = xml_left[i]
                .checked_sub(bytes.len())
                .ok_or("Too much LTFS history metadata.")?;
        }
        if counts[i] > records::MAX_RECORDS as u64 {
            return Err("Update would exceed the partition record limit.".into());
        }
    }
    let index_bytes = xml
        .iter()
        .chain(&checkpoints)
        .map(|x| x.len() as u64)
        .sum::<u64>();
    let added = inputs.files.iter().map(|(_, f)| f.bytes).sum::<u64>();
    let framed = |n: u64| {
        (n / block) * frame_size(block)
            + if n.is_multiple_of(block) {
                0
            } else {
                frame_size(n % block)
            }
    };
    let data_bytes = inputs
        .files
        .iter()
        .map(|(_, f)| framed(f.bytes))
        .sum::<u64>();
    let mut required = ends;
    required[payload_side] += data_bytes;
    required[0] += 8 + framed(xml[0].len() as u64);
    for construct in checkpoints.iter().chain([&xml[1]]) {
        required[1] += 8 + framed(construct.len() as u64);
    }
    let [need_ip, need_dp] = required;
    let plan = json!([
        "ltfs-image-2",
        options.comment,
        options.placement,
        options.incremental_interval,
        env!("CARGO_PKG_VERSION"),
        index.uuid,
        index.generation,
        prefixes,
        original,
        change.source,
        change.kind,
        change.item_path,
        change.new_path,
        inputs.dirs,
        inputs.files
    ]);
    let plan_id = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&plan).map_err(error)?)
    );
    Ok(Prepared {
        xml,
        inputs,
        payload_side,
        checkpoints,
        block: block as usize,
        prefixes,
        details: json!({
            "plan_id":plan_id,"change":change.kind,"item_path":change.item_path,"new_path":change.new_path,
            "comment":options.comment,"placement":options.placement,"incremental_interval":options.incremental_interval,
            "incremental_count":incremental_count,"previous_generation":previous_generation,"generation":index.generation,"added_bytes":added,
            "index_bytes":index_bytes,"data_bytes":data_bytes,"required_bytes":need_ip+need_dp,
            "index_partition_bytes":need_ip,"data_partition_bytes":need_dp,
        }),
    })
}

fn stream(batch: &Incoming, block: usize, file: &mut File) -> Result<()> {
    let mut buffer = vec![0; block];
    for (path, src) in &batch.files {
        let mut input = regular(path)?;
        let mut hash = Sha256::new();
        let mut left = src.bytes;
        while left > 0 {
            let chunk = &mut buffer[..left.min(block as u64) as usize];
            input.read_exact(chunk).map_err(error)?;
            hash.update(&*chunk);
            record(file, chunk)?;
            left -= chunk.len() as u64;
        }
        if input.read(&mut [0]).map_err(error)? != 0
            || format!("{:x}", hash.finalize()) != src.sha256
        {
            return Err("Source changed during LTFS write.".into());
        }
    }
    Ok(())
}

pub(super) fn write_header(f: &mut File, label: &Label, id: &str) -> Result<()> {
    if !id.is_ascii() || id.len() != 6 {
        return Err("Expected six ASCII characters.".into());
    }
    let mut vol1 = [b' '; 80];
    vol1[..4].copy_from_slice(b"VOL1");
    vol1[4..10].copy_from_slice(id.as_bytes());
    vol1[10] = b'L';
    vol1[24..28].copy_from_slice(b"LTFS");
    vol1[79] = b'4';
    record(f, &vol1)?;
    record(f, &[])?;
    record(f, &write_label(label)?)?;
    record(f, &[])?;
    Ok(())
}

enum Origin<'a> {
    New { label: Label, id: &'a str },
    Copy(&'a mut Volume),
}

fn emit(mut origin: Origin, change: &Change, prepared: Prepared, dest: &Path) -> Result<Value> {
    let output_parent = dest
        .parent()
        .ok_or("Missing destination parent.")?
        .canonicalize()
        .map_err(error)?;
    if let Some(src) = change.source
        && output_parent.starts_with(src)
    {
        return Err("Destination must be outside the source.".into());
    }
    let mut required = prepared.details["required_bytes"]
        .as_u64()
        .ok_or("Missing size estimate.")?;
    if let Origin::New { label, .. } = &mut origin {
        label.partition = label.index_partition;
        required += 2 * (frame_size(80) + 8 + frame_size(write_label(label)?.len() as u64));
    }
    ensure_space(&output_parent, required)?;
    let source = match &origin {
        Origin::New { .. } => change.source.ok_or("Missing source.")?,
        Origin::Copy(v) => &v.root,
    };
    let mut out = Output::begin(source, dest)?;
    // Persist both prefixes and all new payload before referencing it,
    // including explicit IP placement. Commit DP indexes before the IP copy.
    let mut files = [out.create_file(NAMES[0])?, out.create_file(NAMES[1])?];
    for (i, f) in files.iter_mut().enumerate() {
        match &mut origin {
            Origin::New { label, id } => {
                label.partition = if i == 0 {
                    label.index_partition
                } else {
                    label.data_partition
                };
                write_header(f, label, id)?;
            }
            Origin::Copy(volume) => {
                if volume.parts[i].prefix(f)? != prepared.prefixes[i] {
                    return Err("Image changed while copying.".into());
                }
            }
        }
        if i == prepared.payload_side {
            stream(&prepared.inputs, prepared.block, f)?;
        }
        f.sync_all().map_err(error)?;
    }
    for i in [1, 0] {
        let f = &mut files[i];
        let earlier = if i == 1 {
            prepared.checkpoints.as_slice()
        } else {
            &[]
        };
        for xml in earlier.iter().chain([&prepared.xml[i]]) {
            record(f, &[])?;
            for chunk in xml.chunks(prepared.block) {
                record(f, chunk)?;
            }
            record(f, &[])?;
        }
        f.sync_all().map_err(error)?;
    }
    drop(files);
    let mut reopened = Volume::open(out.root())?;
    if !reopened.consistent {
        return Err("Incomplete LTFS readback.".into());
    }
    for (p, name) in NAMES.iter().enumerate() {
        let earlier = if p == 1 {
            prepared.checkpoints.as_slice()
        } else {
            &[]
        };
        reopened.parts[p].verify_written(earlier, &prepared.xml[p])?;
        if let Origin::Copy(volume) = &origin {
            let prefix = volume.parts[p].end;
            if digest(&mut regular(&out.root().join(name))?.take(prefix))? != prepared.prefixes[p] {
                return Err("Historical LTFS data readback mismatch.".into());
            }
        } else if let Origin::New { label, id } = &origin {
            let mut expected = label.clone();
            expected.partition = if p == 0 {
                label.index_partition
            } else {
                label.data_partition
            };
            if reopened.parts[p].label != expected || reopened.id != *id {
                return Err("LTFS label readback mismatch.".into());
            }
        }
    }
    if write_index(reopened.head())? != prepared.xml[0] {
        return Err("LTFS metadata readback mismatch.".into());
    }
    let mut info = reopened.describe(reopened.head())?;
    let entries = &reopened.states.last_key_value().unwrap().1.entries;
    let by_name: HashMap<_, _> = entries.iter().map(|e| (e.path.as_str(), e)).collect();
    for (_, src) in &prepared.inputs.files {
        let entry = by_name
            .get(src.path.as_str())
            .ok_or("Missing new LTFS file.")?;
        if extract(&mut reopened.parts, entry, None)? != src.sha256 {
            return Err("New LTFS payload failed verification.".into());
        }
    }
    if Incoming::gather(change)? != prepared.inputs {
        return Err("Source changed. Review a new plan.".into());
    }
    if let Origin::Copy(volume) = origin {
        let mut recheck = Volume::open(&volume.root)?;
        for i in [0, 1] {
            if !recheck.consistent
                || recheck.parts[i].prefix(&mut io::sink())? != prepared.prefixes[i]
            {
                return Err("LTFS input changed. Review a new plan.".into());
            }
        }
        attach(&mut info, prepared.details);
    }
    info["readback_verified"] = json!(true);
    info["verified_new_files"] = json!(prepared.inputs.files.len());
    out.commit();
    Ok(info)
}

fn attach(into: &mut Value, details: Value) {
    if let (Value::Object(a), Value::Object(b)) = (into, details) {
        a.extend(b);
    }
}

pub fn create(source: &Path, id: &str, name: &str, dest: &Path) -> Result<Value> {
    create_version(source, id, name, dest, XML_VERSIONS[0])
}

/// Select the minimum XML format for a fresh offline volume. Keep the label
/// and both initial Full Index versions identical. Never relabel an update.
pub fn create_version(
    source: &Path,
    id: &str,
    name: &str,
    dest: &Path,
    version: &str,
) -> Result<Value> {
    if !XML_VERSIONS.contains(&version) {
        return Err("Choose LTFS XML version 2.4.0 or 2.5.0.".into());
    }
    tapecraft_ltfs::validate_volume(id, name)?;
    let source = archive::canonical_directory(source)?;
    let change = Change {
        kind: "create",
        source: Some(&source),
        item_path: "",
        new_path: "",
    };
    let label = Label {
        version: version.into(),
        creator: creator(),
        format_time: timestamp()?,
        uuid: uuid()?,
        index_partition: 'a',
        data_partition: 'b',
        block_size: BLOCK as u64,
        ..Label::default()
    };
    let index = Index {
        version: version.into(),
        uuid: label.uuid.clone(),
        generation: 1,
        volume_name: name.into(),
        highest_uid: 1,
        entries: vec![Entry {
            directory: true,
            uid: 1,
            ..Entry::default()
        }],
        ..Index::default()
    };
    let prepared = assemble(None, index, &change, &Options::default())?;
    emit(Origin::New { label, id }, &change, prepared, dest)
}

pub(super) fn verify_history(volume: &mut Volume) -> Result<usize> {
    // Check each unique historical hash and mapping once, even when the
    // file was logically deleted. Byte-for-byte copying alone cannot spot
    // payload corruption that predates the plan.
    let mut seen = std::collections::HashSet::new();
    let mut budget = archive::tape::MAX_BYTES;
    for state in volume.states.values() {
        for e in &state.entries {
            let mut hashes = verified_hashes(e).peekable();
            if hashes.peek().is_none() {
                continue;
            }
            let layout = Sha256::new()
                .chain_update(serde_json::to_vec(&(e.length, &e.extents)).map_err(error)?);
            let previous = seen.len();
            for attr in hashes {
                seen.insert(
                    layout
                        .clone()
                        .chain_update(attr.key.as_bytes())
                        .chain_update(attr.value.to_ascii_lowercase())
                        .finalize(),
                );
            }
            // A new algorithm or conflicting value on the same mapping
            // requires a recheck. Stream the bytes once for all comparisons.
            if seen.len() != previous {
                budget = budget
                    .checked_sub(e.length)
                    .ok_or("Verification exceeds 10 TB.")?;
                extract(&mut volume.parts, e, None)?;
            }
        }
    }
    Ok(seen.len())
}

pub(super) fn next(volume: &mut Volume, change: &Change, options: &Options) -> Result<Prepared> {
    if !volume.consistent {
        return Err("No update allowed on an inconsistent LTFS pair.".into());
    }
    if change.lock().is_none()
        && !matches!(
            change.kind,
            "append" | "add" | "replace" | "rename" | "delete" | "commit"
        )
    {
        return Err("Unknown LTFS operation.".into());
    }
    let mut index = volume.head().clone();
    if index.entries.iter().any(|e| e.open_for_write) || (index.locked && change.lock().is_none()) {
        return Err("Locked volume or open files prevent this update.".into());
    }
    let verified = verify_history(volume)?;
    index.generation = index
        .generation
        .checked_add(1)
        .ok_or("Generation exhausted.")?;
    let mut prepared = assemble(Some(volume), index, change, options)?;
    prepared.details["verified_historical_hashes"] = json!(verified);
    Ok(prepared)
}

pub fn plan(root: &Path, change: &Change) -> Result<Value> {
    plan_with(root, change, &Options::default())
}

pub fn plan_with(root: &Path, change: &Change, options: &Options) -> Result<Value> {
    options.check(change)?;
    let mut volume = Volume::open(root)?;
    if matches!(change.kind, "recover" | "sync") {
        return super::recovery::copy_pair(&mut volume, change, None);
    }
    let prepared = next(&mut volume, change, options)?;
    let projected = parse_index(&prepared.xml[0])?;
    let mut info = volume.describe(&projected)?;
    attach(&mut info, prepared.details);
    Ok(info)
}

pub fn apply(root: &Path, change: &Change, id: &str, dest: &Path) -> Result<Value> {
    apply_with(root, change, &Options::default(), id, dest)
}

pub fn apply_with(
    root: &Path,
    change: &Change,
    options: &Options,
    id: &str,
    dest: &Path,
) -> Result<Value> {
    options.check(change)?;
    if id.len() != 64
        || !id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("Supply the plan ID from a reviewed LTFS update.".into());
    }
    let mut volume = Volume::open(root)?;
    if matches!(change.kind, "recover" | "sync") {
        return super::recovery::copy_pair(&mut volume, change, Some((id, dest)));
    }
    let prepared = next(&mut volume, change, options)?;
    if prepared.details["plan_id"] != id {
        return Err("LTFS plan changed. Review a new plan before applying.".into());
    }
    emit(Origin::Copy(&mut volume), change, prepared, dest)
}
