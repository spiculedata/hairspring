//! Reading a checkpoint's `.meta` file (JSON) and `.kern` file (the kernel-side device state) for the one value a restore
//! needs: the instruction pointer the checkpointed CPU resumes at. The `.meta` file lists entries (`device`, `size`,
//! `file_offset`) somewhere in its document. The `vm` entry of one CPU has one of two forms: 344 bytes, or a record of 244
//! bytes, a register area whose length the record gives, and 128 bytes. In both, bytes 200 to 207 are the next instruction
//! pointer; in the second, bytes 228 to 231 are the format number and 232 to 235 the length of the register area. All are
//! little endian. A save at a chosen branch count needs the second form (see [`has_register_area`]).
use serde_json::Value;
use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

/// The size of the short form of the `vm` entry of a one-CPU checkpoint.
pub const VM_ENTRY_SIZE: u64 = 344;
/// The long form: the record, the least and the usual size of the register area, and what follows it.
const RECORD_BYTES: u64 = 244;
const MIN_AREA_BYTES: u64 = 576;
const USUAL_AREA_BYTES: u32 = 832;
const TAIL_BYTES: u64 = 128;
const FORMAT_OFFSET: usize = 228;
const FORMAT: u32 = 0x3255_5056;
const AREA_LEN_OFFSET: usize = 232;
/// Where the next instruction pointer is inside that entry.
const NEXTRIP_OFFSET: usize = 200;
const VM_ENTRY: &str = "vm";
/// How deep the document is searched for entries. The JSON reader itself refuses a document nested deeper than 128, so this
/// is never the limit that matters; the reference decoder has none.
const MAX_DEPTH: usize = 128;
/// The size of the `vmcx` entry the expected module writes. Another size is another module.
pub const VMCX_ENTRY_SIZE: u64 = 1155;

/// Why the pointer could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetaError {
    NotJson,
    NoEntries,
    /// No `vm` entry, or more than one.
    VmEntryMissing,
    VmEntryDuplicated,
    VmEntrySize(u64),
    /// The `vm` entry has the size of the long form, but not its format number or the length it gives.
    VmEntryFormat,
    OutsideKern,
    /// An entry whose device is not text or whose size or offset is not a whole number.
    BadEntry,
    /// The `vmcx` entry is missing or not the size of the expected module's.
    ModuleEntry(Option<u64>),
    /// No `memsize` under `basic metadata`, or one that is not a whole number.
    Memsize,
}

impl std::fmt::Display for MetaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MetaError::NotJson => write!(f, "the checkpoint's description is not readable"),
            MetaError::NoEntries => write!(f, "the checkpoint's description lists no entries"),
            MetaError::VmEntryMissing => write!(f, "the checkpoint has no CPU entry"),
            MetaError::VmEntryDuplicated => write!(f, "the checkpoint has more than one CPU entry"),
            MetaError::VmEntrySize(n) => write!(
                f,
                "the checkpoint's CPU entry is {n} bytes, not a size this version knows"
            ),
            MetaError::VmEntryFormat => write!(
                f,
                "the checkpoint's CPU entry is not of a form this version knows"
            ),
            MetaError::OutsideKern => {
                write!(f, "the checkpoint's CPU entry lies outside its state file")
            }
            MetaError::BadEntry => write!(
                f,
                "the checkpoint's description has an entry that is not well formed"
            ),
            MetaError::Memsize => write!(f, "the checkpoint's description has no memory size"),
            MetaError::ModuleEntry(_) => {
                write!(f, "the checkpoint was not made by the expected module")
            }
        }
    }
}

impl std::error::Error for MetaError {}

fn number(value: &Value) -> Option<u64> {
    match value {
        Value::Number(n) => n.as_u64(),
        Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse().ok()
        }
        _ => None,
    }
}

/// An object that holds all three keys is an entry, and then its values must be well formed: the reference decoder refuses the
/// whole file for an entry with a device that is not text or a size or offset that is not a whole number.
fn collect(node: &Value, depth: usize, out: &mut Vec<(String, u64, u64)>) -> Result<(), MetaError> {
    if depth > MAX_DEPTH {
        return Ok(());
    }
    match node {
        Value::Object(map) => {
            if let (Some(device), Some(size), Some(offset)) =
                (map.get("device"), map.get("size"), map.get("file_offset"))
            {
                let (Value::String(device), Some(size), Some(offset)) =
                    (device, number(size), number(offset))
                else {
                    return Err(MetaError::BadEntry);
                };
                out.push((device.clone(), size, offset));
            }
            map.values().try_for_each(|v| collect(v, depth + 1, out))
        }
        Value::Array(items) => items.iter().try_for_each(|v| collect(v, depth + 1, out)),
        _ => Ok(()),
    }
}

/// The entries by device name as `(size, file_offset)`, and the names that occur more than once.
pub type Entries = (BTreeMap<String, (u64, u64)>, Vec<String>);

/// `device -> (size, file_offset)` for the entries of a `.meta` document, and the names that occur more than once.
pub fn entries(meta: &str) -> Result<Entries, MetaError> {
    let doc: Value = serde_json::from_str(meta).map_err(|_| MetaError::NotJson)?;
    let mut found = Vec::new();
    collect(&doc, 0, &mut found)?;
    if found.is_empty() {
        return Err(MetaError::NoEntries);
    }
    let mut map = BTreeMap::new();
    let mut duplicated = Vec::new();
    for (name, size, offset) in found {
        match map.entry(name.clone()) {
            Entry::Vacant(slot) => {
                slot.insert((size, offset));
            }
            Entry::Occupied(_) if !duplicated.contains(&name) => duplicated.push(name),
            Entry::Occupied(_) => {}
        }
    }
    Ok((map, duplicated))
}

/// The guest memory size the `.meta` file records (`basic metadata`, `memsize`: a number or a string of digits).
pub fn memsize(meta: &str) -> Result<u64, MetaError> {
    let doc: Value = serde_json::from_str(meta).map_err(|_| MetaError::NotJson)?;
    let value = doc
        .get("basic metadata")
        .and_then(|b| b.get("memsize"))
        .ok_or(MetaError::Memsize)?;
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|t| t.parse().ok()))
        .ok_or(MetaError::Memsize)
}

/// The bytes of the one `vm` entry, checked to be of one of the two forms.
fn vm_entry<'a>(meta: &str, kern: &'a [u8]) -> Result<&'a [u8], MetaError> {
    let (map, duplicated) = entries(meta)?;
    if duplicated.iter().any(|n| n == VM_ENTRY) {
        return Err(MetaError::VmEntryDuplicated);
    }
    let &(size, offset) = map.get(VM_ENTRY).ok_or(MetaError::VmEntryMissing)?;
    let short = size == VM_ENTRY_SIZE;
    if !short && size < RECORD_BYTES + MIN_AREA_BYTES + TAIL_BYTES {
        return Err(MetaError::VmEntrySize(size));
    }
    let start = usize::try_from(offset).map_err(|_| MetaError::OutsideKern)?;
    let end = offset
        .checked_add(size)
        .and_then(|e| usize::try_from(e).ok())
        .ok_or(MetaError::OutsideKern)?;
    let entry = kern.get(start..end).ok_or(MetaError::OutsideKern)?;
    if !short {
        let area = u64::from(u32::from_le_bytes(field(entry, AREA_LEN_OFFSET)?));
        if u32::from_le_bytes(field(entry, FORMAT_OFFSET)?) != FORMAT
            || RECORD_BYTES + area + TAIL_BYTES != size
        {
            return Err(MetaError::VmEntryFormat);
        }
    }
    Ok(entry)
}

/// The `N` bytes of `entry` at `at`.
fn field<const N: usize>(entry: &[u8], at: usize) -> Result<[u8; N], MetaError> {
    entry
        .get(at..at + N)
        .and_then(|b| b.try_into().ok())
        .ok_or(MetaError::OutsideKern)
}

/// The restored instruction pointer, from the `.meta` text and the `.kern` bytes.
pub fn restored_rip(meta: &str, kern: &[u8]) -> Result<u64, MetaError> {
    let entry = vm_entry(meta, kern)?;
    Ok(u64::from_le_bytes(field(entry, NEXTRIP_OFFSET)?))
}

/// Whether the `vm` entry is of the form with a register area, which a save at a chosen branch count needs.
pub fn has_register_area(meta: &str, kern: &[u8]) -> Result<bool, MetaError> {
    Ok(vm_entry(meta, kern)?.len() as u64 != VM_ENTRY_SIZE)
}

/// Whether the checkpoint was made by the expected module: exactly one `vmcx` entry, of the expected size.
pub fn check_module(meta: &str) -> Result<(), MetaError> {
    let (map, duplicated) = entries(meta)?;
    if duplicated.iter().any(|n| n == "vmcx") {
        return Err(MetaError::ModuleEntry(None));
    }
    match map.get("vmcx") {
        Some(&(VMCX_ENTRY_SIZE, _)) => Ok(()),
        Some(&(size, _)) => Err(MetaError::ModuleEntry(Some(size))),
        None => Err(MetaError::ModuleEntry(None)),
    }
}

/// A `.meta` text and `.kern` bytes that decode to `rip`, for tests and the fake.
pub fn synthetic(rip: u64) -> (String, Vec<u8>) {
    synthetic_entry(rip, None)
}

/// As [`synthetic`], with the long form of the CPU entry.
pub fn synthetic_with_area(rip: u64) -> (String, Vec<u8>) {
    synthetic_entry(rip, Some(USUAL_AREA_BYTES))
}

fn synthetic_entry(rip: u64, area: Option<u32>) -> (String, Vec<u8>) {
    let lead = 16usize;
    let size = area.map_or(VM_ENTRY_SIZE, |a| RECORD_BYTES + u64::from(a) + TAIL_BYTES);
    let mut kern = vec![0u8; lead + size as usize + 8];
    kern[lead + NEXTRIP_OFFSET..][..8].copy_from_slice(&rip.to_le_bytes());
    if let Some(area) = area {
        kern[lead + FORMAT_OFFSET..][..4].copy_from_slice(&FORMAT.to_le_bytes());
        kern[lead + AREA_LEN_OFFSET..][..4].copy_from_slice(&area.to_le_bytes());
    }
    let meta = serde_json::json!({
        "basic metadata": {"memsize": "268435456"},
        "snapshot": [
            {"device": "vmcx", "size": VMCX_ENTRY_SIZE, "file_offset": 0},
            {"device": "vm", "size": size, "file_offset": lead},
        ]
    });
    (meta.to_string(), kern)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_is_read_from_bytes_200_to_207_of_the_vm_entry() {
        let (meta, kern) = synthetic(0xffff_ffff_8012_3456);
        assert_eq!(restored_rip(&meta, &kern), Ok(0xffff_ffff_8012_3456));
    }

    #[test]
    fn both_forms_of_the_cpu_entry_are_read_and_told_apart() {
        for (made, area) in [(synthetic(5), false), (synthetic_with_area(5), true)] {
            assert_eq!(restored_rip(&made.0, &made.1), Ok(5));
            assert_eq!(has_register_area(&made.0, &made.1), Ok(area));
        }
        // A processor with more register sets writes a longer area.
        let (meta, kern) = synthetic_entry(6, Some(2696));
        assert_eq!(restored_rip(&meta, &kern), Ok(6));
        assert_eq!(has_register_area(&meta, &kern), Ok(true));
    }

    #[test]
    fn a_long_entry_must_have_its_format_number_and_its_own_length() {
        let (meta, good) = synthetic_with_area(5);
        for at in [FORMAT_OFFSET, AREA_LEN_OFFSET, AREA_LEN_OFFSET + 3] {
            let mut bad = good.clone();
            bad[16 + at] ^= 1;
            assert_eq!(restored_rip(&meta, &bad), Err(MetaError::VmEntryFormat));
        }
        for size in [0, 343, 345, 947] {
            let meta = format!(r#"{{"e":[{{"device":"vm","size":{size},"file_offset":0}}]}}"#);
            assert_eq!(
                restored_rip(&meta, &good),
                Err(MetaError::VmEntrySize(size))
            );
        }
    }

    #[test]
    fn entries_are_found_anywhere_in_the_document_and_numbers_may_be_strings() {
        let meta = r#"{"a":{"b":[{"device":"vm","size":"344","file_offset":"4"}]}}"#;
        let mut kern = vec![0u8; 4 + 344];
        kern[204..212].copy_from_slice(&7u64.to_le_bytes());
        assert_eq!(restored_rip(meta, &kern), Ok(7));
    }

    #[test]
    fn a_document_that_is_not_json_or_lists_nothing_is_refused() {
        assert_eq!(restored_rip("nope", &[]), Err(MetaError::NotJson));
        assert_eq!(restored_rip("{}", &[]), Err(MetaError::NoEntries));
        assert_eq!(
            restored_rip(r#"{"x":[1,2]}"#, &[]),
            Err(MetaError::NoEntries)
        );
    }

    #[test]
    fn a_missing_duplicated_or_wrong_sized_vm_entry_is_refused() {
        let missing = r#"{"e":[{"device":"vmcx","size":1,"file_offset":0}]}"#;
        assert_eq!(restored_rip(missing, &[]), Err(MetaError::VmEntryMissing));
        let twice = r#"{"e":[{"device":"vm","size":344,"file_offset":0},{"device":"vm","size":344,"file_offset":0}]}"#;
        assert_eq!(
            restored_rip(twice, &[0; 400]),
            Err(MetaError::VmEntryDuplicated)
        );
        let size = r#"{"e":[{"device":"vm","size":200,"file_offset":0}]}"#;
        assert_eq!(
            restored_rip(size, &[0; 400]),
            Err(MetaError::VmEntrySize(200))
        );
    }

    #[test]
    fn an_entry_outside_the_state_file_is_refused() {
        let (meta, kern) = synthetic(1);
        assert_eq!(
            restored_rip(&meta, &kern[..100]),
            Err(MetaError::OutsideKern)
        );
        let huge = r#"{"e":[{"device":"vm","size":344,"file_offset":18446744073709551615}]}"#;
        assert_eq!(restored_rip(huge, &[0; 400]), Err(MetaError::OutsideKern));
    }

    #[test]
    fn a_nested_entry_is_found_as_the_reference_finds_it_up_to_the_readers_own_limit() {
        let mut text = String::from(r#"{"device":"vm","size":344,"file_offset":0}"#);
        for _ in 0..40 {
            text = format!(r#"{{"x":{text}}}"#);
        }
        assert_eq!(restored_rip(&text, &[0; 400]), Ok(0));
        for _ in 0..200 {
            text = format!("[{text}]");
        }
        assert_eq!(restored_rip(&text, &[0; 400]), Err(MetaError::NotJson));
    }

    #[test]
    fn an_entry_that_is_not_well_formed_refuses_the_whole_file() {
        for bad in [
            r#"{"e":[{"device":5,"size":344,"file_offset":0}]}"#,
            r#"{"e":[{"device":"vm","size":-1,"file_offset":0}]}"#,
            r#"{"e":[{"device":"vm","size":344.5,"file_offset":0}]}"#,
            r#"{"e":[{"device":"vm","size":"+344","file_offset":0}]}"#,
            r#"{"e":[{"device":"vm","size":true,"file_offset":0}]}"#,
        ] {
            assert_eq!(
                restored_rip(bad, &[0; 400]),
                Err(MetaError::BadEntry),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_module_check_wants_one_vmcx_entry_of_the_expected_size() {
        let (meta, _) = synthetic(1);
        assert_eq!(check_module(&meta), Ok(()));
        let old = r#"{"e":[{"device":"vmcx","size":1139,"file_offset":0}]}"#;
        assert_eq!(check_module(old), Err(MetaError::ModuleEntry(Some(1139))));
        let none = r#"{"e":[{"device":"vm","size":344,"file_offset":0}]}"#;
        assert_eq!(check_module(none), Err(MetaError::ModuleEntry(None)));
        let twice = r#"{"e":[{"device":"vmcx","size":1155,"file_offset":0},{"device":"vmcx","size":1155,"file_offset":0}]}"#;
        assert_eq!(check_module(twice), Err(MetaError::ModuleEntry(None)));
    }

    #[test]
    fn errors_say_what_is_wrong() {
        for e in [
            MetaError::NotJson,
            MetaError::NoEntries,
            MetaError::VmEntryMissing,
            MetaError::VmEntryDuplicated,
            MetaError::VmEntrySize(3),
            MetaError::VmEntryFormat,
            MetaError::OutsideKern,
            MetaError::BadEntry,
            MetaError::ModuleEntry(None),
        ] {
            assert!(e.to_string().starts_with("the checkpoint"));
        }
    }
}
