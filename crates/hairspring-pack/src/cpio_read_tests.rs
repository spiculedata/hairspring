use super::*;
use crate::cpio::Writer;

const FILE: Meta = Meta {
    mode: S_IFREG | 0o640,
    uid: 7,
    gid: 8,
    mtime: 9,
};

fn archive(build: impl FnOnce(&mut Writer<Vec<u8>>)) -> Vec<u8> {
    let mut writer = Writer::new(Vec::new());
    build(&mut writer);
    writer.finish().unwrap()
}

/// Every entry, with the bytes of files.
fn all(bytes: &[u8]) -> Result<Vec<(Head, Vec<u8>)>, String> {
    let mut reader = Reader::new(bytes);
    let mut out = Vec::new();
    while let Some(head) = reader.next_entry()? {
        let mut data = Vec::new();
        reader.read_to_end(&mut data).map_err(|e| e.to_string())?;
        out.push((head, data));
    }
    Ok(out)
}

fn sample() -> Vec<u8> {
    archive(|w| {
        w.entry(b"d", S_IFDIR | 0o755, &[]).unwrap();
        w.entry(b"d/l", S_IFLNK | 0o777, b"../../etc").unwrap();
        w.entry_as(b"d/one", &FILE, b"1").unwrap();
        let first = w
            .entry_with_links(b"d/f", &FILE, 5, 3, &mut &b"hello"[..])
            .unwrap();
        w.another_of(b"d/g", &FILE, first.inode, 3).unwrap();
        w.another_of(b"h", &FILE, first.inode, 3).unwrap();
    })
}

#[test]
fn an_archive_of_the_packer_is_read_entry_by_entry() {
    let read = all(&sample()).unwrap();
    let whats: Vec<(&[u8], &What)> = read
        .iter()
        .map(|(head, _)| (head.name.as_slice(), &head.what))
        .collect();
    let file = |size, links, inode| What::File { size, links, inode };
    assert_eq!(
        whats,
        [
            (&b"d"[..], &What::Dir),
            (
                b"d/l",
                &What::Symlink {
                    target: b"../../etc".to_vec()
                }
            ),
            (b"d/one", &file(1, 1, 3)),
            (b"d/f", &file(5, 3, 4)),
            (b"d/g", &What::Again { inode: 4 }),
            (b"h", &What::Again { inode: 4 }),
        ]
    );
    assert_eq!(read[3].0.meta, FILE);
    assert_eq!(
        (read[2].1.as_slice(), read[3].1.as_slice()),
        (&b"1"[..], &b"hello"[..])
    );
}

#[test]
fn files_need_not_be_read() {
    let bytes = sample();
    let mut reader = Reader::new(&bytes[..]);
    let mut count = 0;
    while reader.next_entry().unwrap().is_some() {
        count += 1;
    }
    assert_eq!(count, 6);
}

#[test]
fn an_archive_that_could_write_elsewhere_is_refused() {
    let refused = |build: fn(&mut Writer<Vec<u8>>)| all(&archive(build)).unwrap_err();
    for name in [&b"/a"[..], b"../a", b"./a", b"a/", b"a//b", b"."] {
        let mut writer = Writer::new(Vec::new());
        writer.entry(name, S_IFREG, b"").unwrap();
        assert!(all(&writer.finish().unwrap()).is_err(), "{name:?}");
    }
    let through_a_link = refused(|w| {
        w.entry(b"l", S_IFLNK | 0o777, b"/etc").unwrap();
        w.entry(b"l/passwd", S_IFREG, b"x").unwrap();
    });
    assert!(
        through_a_link.contains("not in a folder"),
        "{through_a_link}"
    );
    let twice = refused(|w| {
        w.entry(b"a", S_IFREG, b"").unwrap();
        w.entry(b"a", S_IFLNK | 0o777, b"/etc").unwrap();
    });
    assert!(twice.contains("twice"), "{twice}");
    refused(|w| w.entry(b"dev", 0o020_666, b"").unwrap());
    refused(|w| w.entry(b"l", S_IFLNK | 0o777, b"").unwrap());
}

#[test]
fn a_file_has_as_many_names_as_it_says() {
    let with_names = |said: u32, names: &[&[u8]]| {
        all(&archive(|w| {
            let first = w.entry_with_links(b"f", &FILE, 1, said, &mut &b"x"[..]);
            let inode = first.unwrap().inode;
            for name in names {
                w.another_of(name, &FILE, inode, said).unwrap();
            }
        }))
    };
    assert!(with_names(2, &[b"g"]).is_ok());
    assert!(with_names(3, &[b"g"]).is_err());
    assert!(with_names(2, &[b"g", b"h"]).is_err());
}

#[test]
fn no_damage_makes_the_reader_panic_and_a_cut_archive_is_refused() {
    let whole = sample();
    for end in 0..whole.len() {
        assert!(all(&whole[..end]).is_err(), "{end}");
    }
    let mut more = whole.clone();
    more.extend_from_slice(b"070701");
    assert!(all(&more).is_err());
    for at in 0..whole.len() {
        for byte in [0, b'0', b'F', 0xff] {
            let mut bytes = whole.clone();
            bytes[at] = byte;
            let _ = all(&bytes);
        }
    }
}
