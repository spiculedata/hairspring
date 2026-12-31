use super::*;

/// One header, with its checksum, and the bytes after it.
fn raw(kind: u8, name: &[u8], link: &[u8], data: &[u8]) -> Vec<u8> {
    let mut header = [0u8; BLOCK];
    put(&mut header, NAME, name);
    put(&mut header, MODE, b"0004755");
    put(&mut header, UID, b"0001747");
    put(&mut header, GID, b"0000106");
    put(&mut header, SIZE, format!("{:011o}", data.len()).as_bytes());
    put(&mut header, MTIME, b"14524500000");
    header[KIND] = kind;
    put(&mut header, LINK, link);
    put(&mut header, MAGIC, USTAR);
    seal(&mut header);
    let mut out = header.to_vec();
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(BLOCK), 0);
    out
}

fn seal(header: &mut [u8; BLOCK]) {
    let sum = checksum(header);
    put(header, CHECKSUM, format!("{sum:06o}\0 ").as_bytes());
}

fn record(key: &str, value: &[u8]) -> Vec<u8> {
    let rest = [key.as_bytes(), b"=", value, b"\n"].concat();
    let mut length = rest.len() + 2;
    while length != format!("{length} ").len() + rest.len() {
        length += 1;
    }
    [format!("{length} ").as_bytes(), &rest].concat()
}

fn read_all(parts: &[Vec<u8>]) -> Result<Vec<Entry>, String> {
    let mut bytes = parts.concat();
    bytes.extend_from_slice(&[0u8; 2 * BLOCK]);
    let mut reader = Reader::new(&bytes[..]);
    let mut entries = Vec::new();
    while let Some(entry) = reader.next_entry()? {
        entries.push(entry);
    }
    Ok(entries)
}

fn refused(parts: &[Vec<u8>]) -> String {
    read_all(parts).unwrap_err()
}

#[test]
fn every_kind_of_entry_is_read_with_its_owner_mode_and_time() {
    let entries = read_all(&[
        raw(b'5', b"./bin/", b"", b""),
        raw(b'0', b"bin/a", b"", b"hello"),
        raw(b'1', b"bin/b", b"bin/a", b""),
        raw(b'2', b"bin/c", b"/../x", b""),
        raw(b'3', b"dev/null", b"", b""),
    ])
    .unwrap();
    let names: Vec<_> = entries
        .iter()
        .map(|e| String::from_utf8_lossy(&e.name).into_owned())
        .collect();
    assert_eq!(names, ["bin", "bin/a", "bin/b", "bin/c", "dev/null"]);
    assert_eq!(entries[1].kind, Kind::File { size: 5 });
    let target = |text: &[u8]| text.to_vec();
    assert_eq!(
        entries[2].kind,
        Kind::HardLink {
            target: target(b"bin/a")
        }
    );
    assert_eq!(
        entries[3].kind,
        Kind::Symlink {
            target: target(b"/../x")
        }
    );
    assert_eq!(entries[4].kind, Kind::Special);
    let a = &entries[1];
    assert_eq!(
        (a.mode, a.uid, a.gid, a.mtime),
        (0o4755, 999, 70, 0o14524500000)
    );
    assert!(!a.has_capability);
}

#[test]
fn the_bytes_of_a_file_can_be_read_or_passed_over() {
    let mut bytes = [
        raw(b'0', b"a", b"", &[1; 700]),
        raw(b'0', b"b", b"", b"bee"),
        raw(b'0', b"c", b"", b"sea"),
    ]
    .concat();
    bytes.extend_from_slice(&[0u8; BLOCK]);
    let mut reader = Reader::new(&bytes[..]);
    reader.next_entry().unwrap();
    reader.read_exact(&mut [0u8; 10]).unwrap();
    reader.next_entry().unwrap();
    let mut text = String::new();
    reader.by_ref().read_to_string(&mut text).unwrap();
    assert_eq!(text, "bee");
    assert_eq!(reader.next_entry().unwrap().unwrap().name, b"c");
    assert_eq!(reader.next_entry(), Ok(None));
}

#[test]
fn extended_headers_give_long_names_large_numbers_and_capabilities() {
    let long = "d/".repeat(120) + "file";
    let records = [
        record("path", long.as_bytes()),
        record("uid", b"4294967294"),
        record("mtime", b"1700000000.5"),
        record("SCHILY.xattr.security.capability", b"\x01\0\0\x02\n=\0"),
        record("comment", b"x"),
    ]
    .concat();
    let entries = read_all(&[
        raw(b'x', b"PaxHeaders", b"", &records),
        raw(b'0', b"short", b"", b"1"),
        raw(b'0', b"next", b"", b""),
    ])
    .unwrap();
    assert_eq!(entries[0].name, long.as_bytes());
    assert_eq!(
        (entries[0].uid, entries[0].mtime),
        (4_294_967_294, 1_700_000_000)
    );
    assert!(entries[0].has_capability);
    assert_eq!(entries[1].name, b"next", "only for the entry after it");
    assert!(!entries[1].has_capability);
}

#[test]
fn a_time_that_does_not_fit_is_the_nearest_that_does() {
    for (time, read) in [("-5.5", 0), ("99999999999", u32::MAX)] {
        let entries = read_all(&[
            raw(b'x', b"p", b"", &record("mtime", time.as_bytes())),
            raw(b'0', b"f", b"", b""),
        ]);
        assert_eq!(entries.unwrap()[0].mtime, read);
    }
}

#[test]
fn gnu_long_names_are_read() {
    let long = "n".repeat(150);
    let entries = read_all(&[
        raw(b'L', b"././@LongLink", b"", format!("{long}\0").as_bytes()),
        raw(
            b'K',
            b"././@LongLink",
            b"",
            format!("t/{long}\0").as_bytes(),
        ),
        raw(b'2', b"short", b"short", b""),
    ])
    .unwrap();
    assert_eq!(entries[0].name, long.as_bytes());
    let target = format!("t/{long}").into_bytes();
    assert_eq!(entries[0].kind, Kind::Symlink { target });
}

#[test]
fn a_name_that_leads_out_of_the_root_is_refused() {
    for name in [
        "../x",
        "a/../../x",
        "/etc/passwd",
        "a//b",
        "a/./b",
        "a/..",
        "..",
    ] {
        for kind in *b"052" {
            let said = refused(&[raw(kind, name.as_bytes(), b"x", b"")]);
            assert!(said.contains("plain path"), "{name}: {said}");
        }
        let said = refused(&[raw(b'1', b"ok", name.as_bytes(), b"")]);
        assert!(said.contains("plain path"), "{name}: {said}");
    }
    for root in ["./", "."] {
        assert_eq!(
            read_all(&[raw(b'5', root.as_bytes(), b"", b"")]),
            Ok(vec![])
        );
    }
}

#[test]
fn a_name_that_the_kernel_would_drop_is_refused() {
    let with_path = |path: String| {
        refused(&[
            raw(b'x', b"p", b"", &record("path", path.as_bytes())),
            raw(b'0', b"f", b"", b""),
        ])
    };
    assert!(with_path("d/".repeat(MAX_NAME_BYTES / 2) + "f").contains("over 4000 bytes"));
    assert!(with_path("n".repeat(256)).contains("over 255 bytes"));
    assert!(with_path("a\0b".into()).contains("plain path"));
}

#[test]
fn damage_and_lies_are_errors_and_never_a_panic() {
    let mut damaged = raw(b'0', b"a", b"", b"x");
    damaged[0] ^= 1;
    assert!(refused(&[damaged]).contains("damaged"));
    let cut = raw(b'0', b"a", b"", &[7; 600]);
    for end in [100, 512, 700] {
        let mut reader = Reader::new(&cut[..end]);
        let read = reader.next_entry().and_then(|_| reader.next_entry());
        assert!(read.unwrap_err().contains("ends in the middle"), "{end}");
    }
    let mut huge = raw(b'x', b"p", b"", b"");
    let header: &mut [u8; BLOCK] = (&mut huge[..BLOCK]).try_into().unwrap();
    put(header, SIZE, b"77777777777");
    seal(header);
    assert!(refused(&[huge.clone()]).contains("too long"));
    huge[KIND] = b'0';
    seal((&mut huge[..BLOCK]).try_into().unwrap());
    assert!(refused(&[huge]).contains("over 4 GiB"));
    for records in [
        "x",
        "9 path=",
        "0 path=a\n",
        "3 path=a\n",
        "999999999999999999999 a=b\n",
        "7 patha\n",
        "18 size=notanumbr\n",
    ] {
        read_all(&[
            raw(b'x', b"p", b"", records.as_bytes()),
            raw(b'0', b"a", b"", b""),
        ])
        .unwrap_err();
    }
    assert!(refused(&[raw(b'S', b"sparse", b"", b"")]).contains("does not know"));
    let sparse = record("GNU.sparse.major", b"1");
    assert!(refused(&[raw(b'x', b"p", b"", &sparse)]).contains("holes"));
}

#[test]
fn a_large_number_in_a_header_is_read_and_one_that_overflows_is_refused() {
    assert_eq!(number(&[0x80, 0, 0, 0, 1, 0, 0, 0]), Ok(1 << 24));
    assert!(number(&[0x80, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
    assert!(number(b"+000001\0").is_err());
    assert!(number(b"0000009\0").is_err());
}

#[test]
fn a_written_archive_reads_back_and_is_the_same_every_time() {
    let write = || {
        let mut writer = Writer::new(Vec::new());
        writer.file("manifest.json", 2, &mut &b"{}"[..]).unwrap();
        writer.file("files/0", 0, &mut &b""[..]).unwrap();
        writer.finish().unwrap()
    };
    let bytes = write();
    assert_eq!(bytes, write());
    assert_eq!(bytes.len(), 5 * BLOCK);
    let mut reader = Reader::new(&bytes[..]);
    let first = reader.next_entry().unwrap().unwrap();
    assert_eq!(first.name, b"manifest.json");
    assert_eq!((first.mode, first.uid, first.mtime), (0o600, 0, 0));
    let mut data = Vec::new();
    reader.by_ref().read_to_end(&mut data).unwrap();
    assert_eq!(data, b"{}");
    assert_eq!(reader.next_entry().unwrap().unwrap().name, b"files/0");
    assert_eq!(reader.next_entry(), Ok(None));
}

#[test]
fn a_file_that_is_not_as_long_as_it_was_is_not_written_as_if_it_were() {
    let mut writer = Writer::new(Vec::new());
    assert!(writer.file("a", 3, &mut &b"12"[..]).is_err());
    assert!(writer.file("a", 1, &mut &b"12"[..]).is_err());
}

/// Archives with a few random bytes changed, and the checksum made right again half of the time.
#[test]
fn no_change_to_an_archive_makes_the_reader_panic_or_run_on() {
    let records = [record("path", b"a/b"), record("size", b"5")].concat();
    let whole = [
        raw(b'x', b"p", b"", &records),
        raw(b'0', b"short", b"", b"hello"),
        raw(b'L', b"l", b"", b"long/name\0"),
        raw(b'1', b"link", b"a/b", b""),
        vec![0; 2 * BLOCK],
    ]
    .concat();
    let mut state = 1u64;
    let mut next = |below: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % below
    };
    for _ in 0..20_000 {
        let mut bytes = whole.clone();
        for _ in 0..1 + next(3) {
            let at = next(bytes.len());
            bytes[at] = next(256) as u8;
        }
        if next(2) == 0 {
            for header in bytes.as_chunks_mut::<BLOCK>().0 {
                if &header[MAGIC] == USTAR {
                    seal(header);
                }
            }
        }
        let mut reader = Reader::new(&bytes[..]);
        let mut entries = 0;
        while let Ok(Some(entry)) = reader.next_entry() {
            assert_eq!(plain_name(&entry.name), Ok(Some(entry.name.clone())));
            entries += 1;
            assert!(entries <= whole.len() / BLOCK);
        }
    }
}

#[test]
fn a_size_in_an_extended_header_goes_before_the_one_in_the_header() {
    let records = record("size", b"5");
    let mut file = raw(b'0', b"big", b"", b"hello");
    // As for a file too large for the field: the header says 0.
    let mut header: [u8; BLOCK] = file[..BLOCK].try_into().unwrap();
    put(&mut header, SIZE, b"00000000000");
    seal(&mut header);
    file[..BLOCK].copy_from_slice(&header);
    let entries = read_all(&[
        raw(b'x', b"p", b"", &records),
        file,
        raw(b'0', b"next", b"", b""),
    ]);
    let entries = entries.unwrap();
    assert_eq!(entries[0].kind, Kind::File { size: 5 });
    assert_eq!(entries[1].name, b"next");
}

#[test]
fn a_long_name_can_be_in_two_fields() {
    let mut entry = raw(b'0', b"file", b"", b"");
    let mut header: [u8; BLOCK] = entry[..BLOCK].try_into().unwrap();
    put(&mut header, PREFIX, b"usr/share");
    seal(&mut header);
    entry[..BLOCK].copy_from_slice(&header);
    let read = |entry: &[u8]| read_all(&[entry.to_vec()]).unwrap()[0].name.clone();
    assert_eq!(read(&entry), b"usr/share/file");
    // The older format has other things there.
    put(&mut header, MAGIC, b"ustar  \0");
    seal(&mut header);
    entry[..BLOCK].copy_from_slice(&header);
    assert_eq!(read(&entry), b"file");
}

#[test]
fn headers_that_never_come_to_a_file_have_an_end() {
    for header in [
        raw(b'g', b"g", b"", &record("comment", b"x")),
        raw(b'x', b"p", b"", &record("comment", b"x")),
        raw(b'5', b"./", b"", b""),
    ] {
        let mut some = vec![header.clone(); 60];
        some.push(raw(b'0', b"f", b"", b""));
        assert_eq!(read_all(&some).unwrap().len(), 1);
        assert!(refused(&vec![header; 100]).contains("too many headers"));
    }
}
