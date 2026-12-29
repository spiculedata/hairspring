//! Whether the program a target names can certainly not start in the guest, decided on the host before any VM is started. The
//! guest finds out only after a prepare of minutes; the host can see in the tree it is about to pack that the program is not
//! there, is not a file, has no execute bit at all, is for another processor or another object format, or needs an
//! interpreter (the dynamic loader of a dynamically linked program, or the one named by a `#!` line) the tree does not hold.
//!
//! The rule is to refuse only what certainly cannot start. In every doubtful case (a header that is cut short or
//! malformed, a relative interpreter, a script of scripts, an unknown file) there is no opinion and the guest decides.
//!
//! Paths are resolved inside the tree only: a link is followed within it, an absolute link target starts at its root, and
//! nothing outside it is ever looked at. Only the tree's regular files are read, and only their first bytes.
use crate::rootwalk::{escape, Node, NodeKind, Tree};
use crate::safe_open::open_regular;
use std::io::{Read, Seek, SeekFrom};

const MAX_LINK_HOPS: usize = 40;
const EXECUTE_BITS: u32 = 0o111;
const ELF_MAGIC: &[u8] = b"\x7fELF";
const ELFCLASS32: u8 = 1;
const ELFCLASS64: u8 = 2;
const EM_386: u16 = 3;
const EM_X86_64: u16 = 62;
const PT_INTERP: u32 = 3;
const MAX_PHDR_TABLE_BYTES: usize = 64 * 1024;
const MAX_INTERP_BYTES: usize = 4096;
/// What the kernel reads of a script to find its interpreter.
const SHEBANG_BYTES: usize = 256;
/// The first bytes read of a program: enough for either ELF header and a `#!` line.
const HEAD_BYTES: usize = 256;
/// Object formats of other systems, which no Linux kernel runs: Mach-O (both byte orders, 32 and 64 bits) and a Windows
/// executable. `CAFEBABE` is not here: a Java class file and a universal Mach-O binary share it.
const FOREIGN_MAGIC: [(&[u8], &str); 5] = [
    (b"\xfe\xed\xfa\xce", "Mach-O"),
    (b"\xfe\xed\xfa\xcf", "Mach-O"),
    (b"\xce\xfa\xed\xfe", "Mach-O"),
    (b"\xcf\xfa\xed\xfe", "Mach-O"),
    (b"MZ", "Windows"),
];

/// Checks `program`, an absolute path in the guest, against `tree`, the tree of `rootfs`. `Err` holds text that names the
/// program and the rootfs, and is given only for what certainly cannot start.
pub fn check_program(tree: &Tree, rootfs: &str, program: &str) -> Result<(), String> {
    let ctx = Ctx {
        tree,
        rootfs: escape(rootfs.as_bytes()),
    };
    ctx.check(program.as_bytes(), false)
}

struct Ctx<'a> {
    tree: &'a Tree,
    /// The rootfs as text that is safe to show.
    rootfs: String,
}

impl Ctx<'_> {
    /// `nested` says the file is the interpreter of a script, which is checked as a program but whose own script
    /// interpreter, if it is one, is not followed.
    fn check(&self, path: &[u8], nested: bool) -> Result<(), String> {
        if guest_mounted(path) {
            return Ok(());
        }
        let shown = escape(path);
        let rootfs = &self.rootfs;
        let node = match resolve(self.tree, path) {
            Resolved::File(n) => n,
            Resolved::Missing => {
                return Err(format!(
                    "{shown} is not in the rootfs {rootfs}, so the program cannot start"
                ))
            }
            Resolved::NotAFile => {
                return Err(format!(
                    "{shown} is not a regular file in the rootfs {rootfs} (a directory, or a link that leads nowhere in it)"
                ))
            }
        };
        if node.mode & EXECUTE_BITS == 0 {
            return Err(format!(
                "no execute permission (mode {:04o}) on {shown} in the rootfs {rootfs}; run `chmod +x` on it",
                node.mode & 0o7777
            ));
        }
        let Ok(head) = read_at(node, 0, HEAD_BYTES) else {
            return Ok(());
        };
        if head.starts_with(ELF_MAGIC) {
            return self.check_elf(&shown, node, &head);
        }
        if head.starts_with(b"#!") {
            return if nested {
                Ok(())
            } else {
                self.check_script(&shown, &head)
            };
        }
        for (magic, name) in FOREIGN_MAGIC {
            if head.starts_with(magic) {
                return Err(format!(
                    "the Linux guest cannot run a {name} program: {shown} in the rootfs {rootfs} is one"
                ));
            }
        }
        Ok(())
    }

    fn check_elf(&self, shown: &str, node: &Node, head: &[u8]) -> Result<(), String> {
        let rootfs = &self.rootfs;
        let bad = |what: &str| {
            format!("not an x86 Linux program ({what}): {shown} in the rootfs {rootfs}")
        };
        let Some(layout) = ElfLayout::of(head) else {
            return Ok(());
        };
        if layout.machine != EM_X86_64 && layout.machine != EM_386 {
            return Err(bad(&format!("its machine number is {}", layout.machine)));
        }
        let Some(interpreter) = layout.interpreter(node) else {
            return Ok(());
        };
        // A relative name is looked for from the program's directory in the guest, which is not known here.
        if !interpreter.starts_with(b"/") || guest_mounted(&interpreter) {
            return Ok(());
        }
        if matches!(resolve(self.tree, &interpreter), Resolved::Missing) {
            return Err(format!(
                "{shown} needs {}, which is not in the rootfs {rootfs}",
                escape(&interpreter)
            ));
        }
        Ok(())
    }

    fn check_script(&self, shown: &str, head: &[u8]) -> Result<(), String> {
        let rootfs = &self.rootfs;
        let window = &head[..head.len().min(SHEBANG_BYTES)];
        // No newline within what the kernel reads: no opinion.
        let Some(line_end) = window.iter().position(|b| *b == b'\n') else {
            return Ok(());
        };
        let line = &window[2..line_end];
        let start = line
            .iter()
            .position(|b| *b != b' ' && *b != b'\t')
            .unwrap_or(line.len());
        let line = &line[start..];
        let end = line
            .iter()
            .position(|b| *b == b' ' || *b == b'\t')
            .unwrap_or(line.len());
        let interpreter = &line[..end];
        if interpreter.is_empty() {
            return Ok(());
        }
        // A file of exactly that name, carriage return included, is what the guest would find.
        let named_with_return = interpreter.ends_with(b"\r")
            && !matches!(resolve(self.tree, interpreter), Resolved::Missing);
        if interpreter.ends_with(b"\r") && !named_with_return {
            let name = escape(interpreter);
            return Err(format!(
                "Windows line endings: the `#!` line of {shown} in the rootfs {rootfs} names `{name}`, with a carriage return at the end, which the guest looks for and cannot find; convert the file to Unix line endings"
            ));
        }
        // A relative interpreter is looked for from the program's directory in the guest, which is not known here.
        if !interpreter.starts_with(b"/") || guest_mounted(interpreter) {
            return Ok(());
        }
        let name = escape(interpreter);
        if matches!(resolve(self.tree, interpreter), Resolved::Missing) {
            return Err(format!(
                "{shown} is a script that needs {name}, which is not in the rootfs {rootfs}"
            ));
        }
        self.check(interpreter, true)
            .map_err(|why| format!("{shown} is a script that needs {name}; {why}"))
    }
}

/// Whether `path` is under a directory the guest mounts over whatever the tree holds there.
fn guest_mounted(path: &[u8]) -> bool {
    ["/proc", "/sys", "/dev"].iter().any(|dir| {
        path.strip_prefix(dir.as_bytes())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(b"/"))
    })
}

/// The parts of an ELF header this check reads, with every read checked.
struct ElfLayout {
    machine: u16,
    phoff: u64,
    phentsize: usize,
    phnum: usize,
    class64: bool,
}

fn u16_at(buf: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        buf.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(buf: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        buf.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn u64_at(buf: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        buf.get(at..at.checked_add(8)?)?.try_into().ok()?,
    ))
}

impl ElfLayout {
    /// `None` for a header that is cut short or of a class this check does not know: no opinion.
    fn of(head: &[u8]) -> Option<ElfLayout> {
        let class = *head.get(4)?;
        let machine = u16_at(head, 18)?;
        let (phoff, phentsize, phnum) = match class {
            ELFCLASS64 => (u64_at(head, 32)?, u16_at(head, 54)?, u16_at(head, 56)?),
            ELFCLASS32 => (
                u64::from(u32_at(head, 28)?),
                u16_at(head, 42)?,
                u16_at(head, 44)?,
            ),
            _ => return None,
        };
        Some(ElfLayout {
            machine,
            phoff,
            phentsize: usize::from(phentsize),
            phnum: usize::from(phnum),
            class64: class == ELFCLASS64,
        })
    }

    /// The interpreter a `PT_INTERP` header names. `None` when there is none, or the table or the name cannot be read
    /// whole: no opinion.
    fn interpreter(&self, node: &Node) -> Option<Vec<u8>> {
        let entry_min = if self.class64 { 56 } else { 32 };
        if self.phentsize < entry_min || self.phnum == 0 {
            return None;
        }
        let table_bytes = self.phentsize.checked_mul(self.phnum)?;
        if table_bytes > MAX_PHDR_TABLE_BYTES {
            return None;
        }
        let table = read_at(node, self.phoff, table_bytes).ok()?;
        if table.len() != table_bytes {
            return None;
        }
        for index in 0..self.phnum {
            let entry = table.get(index.checked_mul(self.phentsize)?..)?;
            if u32_at(entry, 0)? != PT_INTERP {
                continue;
            }
            let (offset, size) = if self.class64 {
                (u64_at(entry, 8)?, u64_at(entry, 32)?)
            } else {
                (u64::from(u32_at(entry, 4)?), u64::from(u32_at(entry, 16)?))
            };
            let size = usize::try_from(size).ok()?;
            if size == 0 || size > MAX_INTERP_BYTES {
                return None;
            }
            let mut text = read_at(node, offset, size).ok()?;
            if text.len() != size {
                return None;
            }
            let end = text.iter().position(|b| *b == 0)?;
            text.truncate(end);
            return (!text.is_empty()).then_some(text);
        }
        None
    }
}

enum Resolved<'a> {
    File(&'a Node),
    Missing,
    NotAFile,
}

/// Follows `path` inside `tree`: each component in turn, a link by its target (an absolute target from the root, a relative
/// one from the link's directory), `..` never above the root.
fn resolve<'a>(tree: &'a Tree, path: &[u8]) -> Resolved<'a> {
    let mut pending: Vec<Vec<u8>> = components(path).into_iter().rev().collect();
    let mut here: Vec<Vec<u8>> = Vec::new();
    let mut hops = 0;
    while let Some(part) = pending.pop() {
        match part.as_slice() {
            b"" | b"." => continue,
            b".." => {
                here.pop();
                continue;
            }
            _ => {}
        }
        here.push(part);
        let rel = here.join(&b'/');
        let Some(node) = tree.nodes.iter().find(|n| n.rel == rel) else {
            return Resolved::Missing;
        };
        match &node.kind {
            NodeKind::Link { target } => {
                hops += 1;
                if hops > MAX_LINK_HOPS {
                    return Resolved::NotAFile;
                }
                here.pop();
                if target.starts_with(b"/") {
                    here.clear();
                }
                pending.extend(components(target).into_iter().rev());
            }
            NodeKind::Dir if pending.is_empty() => return Resolved::NotAFile,
            NodeKind::Dir => {}
            NodeKind::File { .. } if pending.is_empty() => return Resolved::File(node),
            NodeKind::File { .. } => return Resolved::Missing,
            // A text file of the host's own is never a program.
            NodeKind::Text { .. } => return Resolved::NotAFile,
        }
    }
    Resolved::NotAFile
}

fn components(path: &[u8]) -> Vec<Vec<u8>> {
    path.split(|b| *b == b'/').map(<[u8]>::to_vec).collect()
}

/// Up to `count` bytes of the file at `offset`; fewer when the file ends first.
fn read_at(node: &Node, offset: u64, count: usize) -> std::io::Result<Vec<u8>> {
    let mut file = open_regular(&node.path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut out = Vec::new();
    file.take(u64::try_from(count).unwrap_or(0))
        .read_to_end(&mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rootwalk::walk;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::path::{Path, PathBuf};

    const ELFDATA2LSB: u8 = 1;
    const ELF64_HEADER: usize = 64;
    const ELF32_HEADER: usize = 52;
    const PHDR64: usize = 56;
    const PHDR32: usize = 32;
    const LOADER: &str = "/lib64/ld-linux-x86-64.so.2";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hs-dhyve-prog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A minimal 64-bit ELF with, when `interp` is given, one `PT_INTERP` header and its text.
    fn elf(machine: u16, osabi: u8, interp: Option<&str>) -> Vec<u8> {
        let mut out = vec![0u8; ELF64_HEADER];
        out[..4].copy_from_slice(ELF_MAGIC);
        out[4] = ELFCLASS64;
        out[5] = ELFDATA2LSB;
        out[6] = 1;
        out[7] = osabi;
        out[18..20].copy_from_slice(&machine.to_le_bytes());
        if let Some(text) = interp {
            out[32..40].copy_from_slice(&64u64.to_le_bytes());
            out[54..56].copy_from_slice(&u16::try_from(PHDR64).unwrap().to_le_bytes());
            out[56..58].copy_from_slice(&1u16.to_le_bytes());
            let mut phdr = vec![0u8; PHDR64];
            phdr[0..4].copy_from_slice(&PT_INTERP.to_le_bytes());
            phdr[8..16].copy_from_slice(&120u64.to_le_bytes());
            phdr[32..40].copy_from_slice(&u64::try_from(text.len() + 1).unwrap().to_le_bytes());
            out.extend(phdr);
            out.extend(text.as_bytes());
            out.push(0);
        }
        out
    }

    /// The same for 32-bit x86.
    fn elf32(interp: Option<&str>) -> Vec<u8> {
        let mut out = vec![0u8; ELF32_HEADER];
        out[..4].copy_from_slice(ELF_MAGIC);
        out[4] = ELFCLASS32;
        out[5] = ELFDATA2LSB;
        out[18..20].copy_from_slice(&EM_386.to_le_bytes());
        if let Some(text) = interp {
            out[28..32].copy_from_slice(&52u32.to_le_bytes());
            out[42..44].copy_from_slice(&u16::try_from(PHDR32).unwrap().to_le_bytes());
            out[44..46].copy_from_slice(&1u16.to_le_bytes());
            let mut phdr = vec![0u8; PHDR32];
            phdr[0..4].copy_from_slice(&PT_INTERP.to_le_bytes());
            phdr[4..8].copy_from_slice(&84u32.to_le_bytes());
            phdr[16..20].copy_from_slice(&u32::try_from(text.len() + 1).unwrap().to_le_bytes());
            out.extend(phdr);
            out.extend(text.as_bytes());
            out.push(0);
        }
        out
    }

    fn put(root: &Path, rel: &str, bytes: &[u8], mode: u32) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, bytes).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn verdict(root: &Path, program: &str) -> Result<(), String> {
        let tree = walk(root).unwrap();
        check_program(&tree, "/the/rootfs", program)
    }

    #[test]
    fn a_static_x86_64_program_passes_whatever_its_osabi() {
        let root = scratch("ok");
        for (name, osabi) in [("sysv", 0), ("gnu", 3), ("freebsd", 9), ("odd", 255)] {
            put(
                &root,
                &format!("bin/{name}"),
                &elf(EM_X86_64, osabi, None),
                0o755,
            );
            assert_eq!(verdict(&root, &format!("/bin/{name}")), Ok(()), "{name}");
        }
    }

    #[test]
    fn any_execute_bit_is_enough_and_none_is_refused() {
        let root = scratch("bits");
        for mode in [0o100, 0o010, 0o001, 0o755, 0o4755] {
            put(&root, "bin/app", &elf(EM_X86_64, 0, None), mode);
            assert_eq!(verdict(&root, "/bin/app"), Ok(()), "{mode:o}");
        }
        for mode in [0o644, 0o000, 0o600] {
            put(&root, "bin/app", &elf(EM_X86_64, 0, None), mode);
            let why = verdict(&root, "/bin/app").unwrap_err();
            assert!(why.contains("no execute permission"), "{mode:o}: {why}");
        }
    }

    #[test]
    fn a_missing_program_is_refused_by_name_with_the_rootfs() {
        let root = scratch("missing");
        assert_eq!(
            verdict(&root, "/no-such-program").unwrap_err(),
            "/no-such-program is not in the rootfs /the/rootfs, so the program cannot start"
        );
    }

    #[test]
    fn a_directory_and_a_file_in_the_way_are_refused() {
        let root = scratch("dir");
        put(&root, "bin/app", &elf(EM_X86_64, 0, None), 0o755);
        assert!(verdict(&root, "/bin")
            .unwrap_err()
            .contains("not a regular file"));
        assert!(verdict(&root, "/bin/app/x")
            .unwrap_err()
            .contains("not in the rootfs"));
    }

    #[test]
    fn another_processor_or_another_object_format_is_refused() {
        let root = scratch("arch");
        put(&root, "bin/arm", &elf(183, 0, None), 0o755);
        assert!(verdict(&root, "/bin/arm")
            .unwrap_err()
            .contains("machine number is 183"));
        put(
            &root,
            "bin/macho",
            b"\xcf\xfa\xed\xfe\x07\x00\x00\x01",
            0o755,
        );
        assert!(verdict(&root, "/bin/macho").unwrap_err().contains("Mach-O"));
        put(&root, "bin/pe.exe", b"MZ\x90\x00\x03", 0o755);
        assert!(verdict(&root, "/bin/pe.exe")
            .unwrap_err()
            .contains("Windows"));
    }

    #[test]
    fn a_32_bit_x86_program_passes_and_its_interpreter_is_still_checked() {
        let root = scratch("x86");
        put(&root, "bin/old", &elf32(None), 0o755);
        assert_eq!(verdict(&root, "/bin/old"), Ok(()));
        put(&root, "bin/dyn", &elf32(Some("/lib/ld-linux.so.2")), 0o755);
        assert_eq!(
            verdict(&root, "/bin/dyn").unwrap_err(),
            "/bin/dyn needs /lib/ld-linux.so.2, which is not in the rootfs /the/rootfs"
        );
        put(&root, "lib/ld-linux.so.2", b"x", 0o755);
        assert_eq!(verdict(&root, "/bin/dyn"), Ok(()));
    }

    #[test]
    fn a_missing_loader_is_named() {
        let root = scratch("loader");
        put(&root, "bin/app", &elf(EM_X86_64, 0, Some(LOADER)), 0o755);
        assert_eq!(
            verdict(&root, "/bin/app").unwrap_err(),
            "/bin/app needs /lib64/ld-linux-x86-64.so.2, which is not in the rootfs /the/rootfs"
        );
        put(&root, "lib64/ld-linux-x86-64.so.2", b"x", 0o755);
        assert_eq!(verdict(&root, "/bin/app"), Ok(()));
    }

    #[test]
    fn links_are_followed_inside_the_rootfs_and_never_out_of_it() {
        let root = scratch("links");
        put(
            &root,
            "bin/app",
            &elf(EM_X86_64, 0, Some("/lib64/ld.so")),
            0o755,
        );
        put(&root, "usr/lib/real-ld.so", b"x", 0o755);
        std::fs::create_dir_all(root.join("lib64")).unwrap();
        symlink("/usr/lib/real-ld.so", root.join("lib64/ld.so")).unwrap();
        assert_eq!(verdict(&root, "/bin/app"), Ok(()));
        std::fs::remove_file(root.join("lib64/ld.so")).unwrap();
        // This target exists on the host, and is not in the rootfs.
        symlink("/bin/sh", root.join("lib64/ld.so")).unwrap();
        assert!(verdict(&root, "/bin/app")
            .unwrap_err()
            .contains("which is not in the rootfs"));
        std::fs::remove_file(root.join("lib64/ld.so")).unwrap();
        symlink("../../../../usr/lib/real-ld.so", root.join("lib64/ld.so")).unwrap();
        assert_eq!(verdict(&root, "/bin/app"), Ok(()));
    }

    #[test]
    fn a_link_loop_is_refused_and_a_link_to_the_program_is_followed() {
        let root = scratch("loop");
        symlink("b", root.join("a")).unwrap();
        symlink("a", root.join("b")).unwrap();
        assert!(verdict(&root, "/a")
            .unwrap_err()
            .contains("not a regular file"));
        put(&root, "bin/real", &elf(EM_X86_64, 0, None), 0o755);
        symlink("real", root.join("bin/app")).unwrap();
        assert_eq!(verdict(&root, "/bin/app"), Ok(()));
    }

    #[test]
    fn a_script_needs_its_interpreter_and_the_interpreters_own_loader_is_named_as_the_missing_file()
    {
        let root = scratch("script");
        put(&root, "bin/run.sh", b"#!/bin/sh\necho hi\n", 0o755);
        assert_eq!(
            verdict(&root, "/bin/run.sh").unwrap_err(),
            "/bin/run.sh is a script that needs /bin/sh, which is not in the rootfs /the/rootfs"
        );
        // /bin/sh is there; its loader is not. The file that is missing is the loader, and its user is /bin/sh.
        put(&root, "bin/sh", &elf(EM_X86_64, 0, Some(LOADER)), 0o755);
        let why = verdict(&root, "/bin/run.sh").unwrap_err();
        assert_eq!(
            why,
            "/bin/run.sh is a script that needs /bin/sh; /bin/sh needs /lib64/ld-linux-x86-64.so.2, which is not in the rootfs /the/rootfs"
        );
        put(&root, "lib64/ld-linux-x86-64.so.2", b"x", 0o755);
        assert_eq!(verdict(&root, "/bin/run.sh"), Ok(()));
        put(&root, "bin/env-run", b"#!/usr/bin/env python3\n", 0o755);
        assert!(verdict(&root, "/bin/env-run")
            .unwrap_err()
            .contains("needs /usr/bin/env"));
    }

    #[test]
    fn the_script_cases_that_are_not_certain_give_no_opinion() {
        let root = scratch("doubt");
        // A relative interpreter, a script of scripts, a `#!` with no interpreter, a line longer than the kernel reads.
        put(&root, "bin/rel", b"#!bin/sh\n", 0o755);
        assert_eq!(verdict(&root, "/bin/rel"), Ok(()));
        put(&root, "bin/inner", b"#!/bin/missing\n", 0o755);
        put(&root, "bin/outer", b"#!/bin/inner\n", 0o755);
        assert_eq!(verdict(&root, "/bin/outer"), Ok(()));
        put(&root, "bin/bare", b"#!\n", 0o755);
        assert_eq!(verdict(&root, "/bin/bare"), Ok(()));
        let mut long = b"#!".to_vec();
        long.extend(vec![b'x'; 400]);
        put(&root, "bin/long", &long, 0o755);
        assert_eq!(verdict(&root, "/bin/long"), Ok(()));
        // A file that is neither: the guest decides.
        put(&root, "bin/plain", b"echo hi\n", 0o755);
        assert_eq!(verdict(&root, "/bin/plain"), Ok(()));
        // Blanks after `#!` and arguments after the interpreter are the kernel's own rule.
        put(&root, "bin/sh", &elf(EM_X86_64, 0, None), 0o755);
        put(&root, "bin/blank", b"#!  /bin/sh -e\n", 0o755);
        assert_eq!(verdict(&root, "/bin/blank"), Ok(()));
    }

    #[test]
    fn windows_line_endings_in_the_shebang_are_named_as_such() {
        let root = scratch("crlf");
        put(&root, "bin/sh", &elf(EM_X86_64, 0, None), 0o755);
        put(&root, "bin/run.sh", b"#!/bin/sh\r\necho hi\r\n", 0o755);
        let why = verdict(&root, "/bin/run.sh").unwrap_err();
        assert!(why.contains("Windows line endings"), "{why}");
        assert!(why.contains("/bin/sh\\x0d"), "{why}");
    }

    #[test]
    fn control_bytes_in_names_are_never_printed_raw() {
        let root = scratch("escape");
        let why = verdict(&root, "/bin/\u{1b}[31mred").unwrap_err();
        assert!(!why.contains('\u{1b}'), "{why:?}");
        let tree = walk(&root).unwrap();
        let why = check_program(&tree, "/the\n/root\u{1b}fs", "/x").unwrap_err();
        assert!(!why.contains('\n') && !why.contains('\u{1b}'), "{why:?}");
    }

    #[test]
    fn a_malformed_or_cut_elf_never_panics_and_gives_no_refusal_it_cannot_justify() {
        let root = scratch("fuzz");
        for source in [elf(EM_X86_64, 0, Some(LOADER)), elf32(Some("/lib/ld.so"))] {
            for len in 0..=source.len() {
                put(&root, "bin/cut", &source[..len], 0o755);
                let _ = verdict(&root, "/bin/cut");
            }
        }
        // Header fields at their extremes, and bytes from a simple generator.
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for round in 0..400 {
            let mut bytes = if round % 2 == 0 {
                elf(EM_X86_64, 0, Some(LOADER))
            } else {
                elf32(Some("/lib/ld.so"))
            };
            for _ in 0..(1 + round % 12) {
                let at = usize::try_from(next() % u64::try_from(bytes.len()).unwrap()).unwrap();
                bytes[at] = u8::try_from(next() & 0xff).unwrap();
            }
            if round % 5 == 0 {
                for field in [32, 54, 56, 28, 42, 44] {
                    if let Some(slot) = bytes.get_mut(field..field + 2) {
                        slot.copy_from_slice(&[0xff, 0xff]);
                    }
                }
            }
            put(&root, "bin/fuzz", &bytes, 0o755);
            let _ = verdict(&root, "/bin/fuzz");
        }
        // A table that lies past the end of the file, or whose entries are huge, is no opinion.
        let mut far = elf(EM_X86_64, 0, Some(LOADER));
        far[32..40].copy_from_slice(&u64::MAX.to_le_bytes());
        put(&root, "bin/far", &far, 0o755);
        assert_eq!(verdict(&root, "/bin/far"), Ok(()));
        let mut huge = elf(EM_X86_64, 0, Some(LOADER));
        huge[54..56].copy_from_slice(&u16::MAX.to_le_bytes());
        huge[56..58].copy_from_slice(&u16::MAX.to_le_bytes());
        put(&root, "bin/huge", &huge, 0o755);
        assert_eq!(verdict(&root, "/bin/huge"), Ok(()));
    }

    #[test]
    fn the_elf_data_byte_is_ignored_and_only_the_machine_decides() {
        let root = scratch("data");
        for data in [0u8, 1, 2, 9] {
            let mut bytes = elf(EM_X86_64, 0, None);
            bytes[5] = data;
            put(&root, "bin/app", &bytes, 0o755);
            assert_eq!(verdict(&root, "/bin/app"), Ok(()), "data byte {data}");
        }
    }

    #[test]
    fn an_interpreter_file_named_with_a_carriage_return_is_found_first() {
        let root = scratch("crname");
        put(&root, "bin/run.sh", b"#!/bin/sh\r\n", 0o755);
        put(&root, "bin/sh\r", &elf(EM_X86_64, 0, None), 0o755);
        assert_eq!(verdict(&root, "/bin/run.sh"), Ok(()));
        std::fs::remove_file(root.join("bin/sh\r")).unwrap();
        assert!(verdict(&root, "/bin/run.sh")
            .unwrap_err()
            .contains("Windows line endings"));
    }

    #[test]
    fn paths_under_proc_sys_and_dev_are_left_to_the_guest() {
        let root = scratch("mounted");
        put(
            &root,
            "bin/a",
            &elf(EM_X86_64, 0, Some("/proc/self/exe-loader")),
            0o755,
        );
        assert_eq!(verdict(&root, "/bin/a"), Ok(()));
        put(&root, "bin/b", b"#!/dev/fd/9\n", 0o755);
        assert_eq!(verdict(&root, "/bin/b"), Ok(()));
        assert_eq!(verdict(&root, "/proc/self/exe"), Ok(()));
        assert_eq!(verdict(&root, "/sys/x"), Ok(()));
        assert_eq!(verdict(&root, "/dev/null"), Ok(()));
        // A name that only starts like one of them is an ordinary path.
        assert!(verdict(&root, "/procs/x")
            .unwrap_err()
            .contains("not in the rootfs"));
        assert!(guest_mounted(b"/dev") && !guest_mounted(b"/devx"));
    }
}
