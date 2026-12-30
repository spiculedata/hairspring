/* Adds the seeded entropy to the guest's random generator (HS_RNG_PHASE). Shared by the ordinary run and ready mode's restore. */
#ifndef HS_ENTROPY_H
#define HS_ENTROPY_H

#include "hs_rng.h"

#include <fcntl.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

#include <linux/random.h>

/* 0, or -1 with errno set. */
static inline int add_entropy(const hs_prelude *pre)
{
	struct {
		int entropy_count;
		int buf_size;
		unsigned char buf[HS_ENTROPY_BYTES];
	} info;
	int fd = open("/dev/random", O_RDONLY | O_CLOEXEC);
	int rc = 0;

	if (fd < 0)
		return -1;
	info.entropy_count = HS_ENTROPY_BYTES * 8;
	info.buf_size = HS_ENTROPY_BYTES;
	memcpy(info.buf, pre->entropy, HS_ENTROPY_BYTES);
	if (ioctl(fd, RNDADDENTROPY, &info) != 0 || ioctl(fd, RNDRESEEDCRNG, 0) != 0)
		rc = -1;
	if (close(fd) != 0)
		rc = -1;
	return rc;
}

#endif
