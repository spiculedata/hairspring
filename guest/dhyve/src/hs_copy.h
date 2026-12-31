/* Copies the content of one folder into another, for a volume that is used for the first time: it starts with what the image has
 * there. Owners, modes and times are kept, links are copied as links and never followed, a hard link becomes a file of its
 * own. Sockets are left out; devices and pipes are made again. POSIX. */
#ifndef HS_COPY_H
#define HS_COPY_H

/* Both are open folders. The owner, mode and time of `to` itself become those of `from`. 0, or -1 with errno set. */
int hs_copy_tree(int from, int to);
/* One file: its bytes, with the given owner and mode. 0, or -1 with errno set. */
int hs_copy_file(const char *from, const char *to, unsigned uid, unsigned gid, unsigned mode);

#endif
