/* Put before dscli.c by one test (cc -include): the first connect after a connection has worked ends in a reset, as it
 * does now and then on Linux when the server is killed while the client connects. */
#include <errno.h>
#include <sys/socket.h>

static int connect_reset_once(int fd, const struct sockaddr *a, socklen_t n) {
    static int worked, done;
    if (worked && !done) {
        done = 1;
        errno = ECONNRESET;
        return -1;
    }
    int r = connect(fd, a, n);
    if (r == 0) worked = 1;
    return r;
}
#define connect connect_reset_once
