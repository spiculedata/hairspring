"""The count the guest recounts below hs/root before it starts a program (see tree_fixtures.txt for the rule): one entry
for each directory, regular file, symbolic link and name of a hard link; a file counts its size rounded up to whole 4096
byte pages, a link one page, a directory nothing. Used by the QEMU tests to write hs/tree for targets they build by hand."""
import os
import stat

PAGE = 4096


def totals(root):
    entries = nbytes = 0
    for dirpath, dirnames, filenames in os.walk(root, followlinks=False):
        for name in dirnames + filenames:
            st = os.lstat(os.path.join(dirpath, name))
            entries += 1
            if stat.S_ISREG(st.st_mode):
                nbytes += -(-st.st_size // PAGE) * PAGE
            elif stat.S_ISLNK(st.st_mode):
                nbytes += PAGE
    return entries, nbytes


def text(root):
    e, b = totals(root)
    return ("entries=%d bytes=%d\n" % (e, b)).encode()


def write_tree_file(target_root):
    """Writes hs/tree for the tree at target_root/hs/root."""
    with open(os.path.join(target_root, "hs", "tree"), "wb") as f:
        f.write(text(os.path.join(target_root, "hs", "root")))
