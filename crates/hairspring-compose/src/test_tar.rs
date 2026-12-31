//! For tests: a tar as `docker export` prints it, made entry by entry. The command line's tests use this file too.

const BLOCK: usize = 512;

pub struct TestTar(Vec<u8>);

impl TestTar {
    pub fn new() -> TestTar {
        TestTar(Vec::new())
    }

    /// Any entry: its kind as tar writes it, its name, the target of a link, its mode, owner, group, time and bytes.
    #[allow(clippy::too_many_arguments)]
    pub fn raw(
        mut self,
        kind: u8,
        name: &str,
        link: &str,
        mode: u32,
        owner: (u32, u32),
        mtime: u32,
        data: &[u8],
    ) -> TestTar {
        let mut header = [0u8; BLOCK];
        let mut put = |at: usize, text: &[u8]| header[at..at + text.len()].copy_from_slice(text);
        put(0, name.as_bytes());
        put(100, format!("{mode:07o}").as_bytes());
        put(108, format!("{:07o}", owner.0).as_bytes());
        put(116, format!("{:07o}", owner.1).as_bytes());
        put(124, format!("{:011o}", data.len()).as_bytes());
        put(136, format!("{mtime:011o}").as_bytes());
        put(148, b"        ");
        put(156, &[kind]);
        put(157, link.as_bytes());
        put(257, b"ustar\x0000");
        let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        self.0.extend_from_slice(&header);
        self.0.extend_from_slice(data);
        self.0.resize(self.0.len().next_multiple_of(BLOCK), 0);
        self
    }

    pub fn dir(self, name: &str) -> TestTar {
        self.raw(b'5', &format!("{name}/"), "", 0o755, (0, 0), 1000, b"")
    }

    pub fn file(self, name: &str, data: &[u8]) -> TestTar {
        self.raw(b'0', name, "", 0o644, (0, 0), 1000, data)
    }

    pub fn symlink(self, name: &str, target: &str) -> TestTar {
        self.raw(b'2', name, target, 0o777, (0, 0), 1000, b"")
    }

    pub fn hard_link(self, name: &str, target: &str) -> TestTar {
        self.raw(b'1', name, target, 0o644, (0, 0), 1000, b"")
    }

    /// Gives the next entry file capabilities.
    pub fn capability(self) -> TestTar {
        let record = b"39 SCHILY.xattr.security.capability=\x01\x02\n";
        self.raw(b'x', "PaxHeaders", "", 0o644, (0, 0), 0, record)
    }

    pub fn end(mut self) -> Vec<u8> {
        self.0.extend_from_slice(&[0u8; 2 * BLOCK]);
        self.0
    }
}
