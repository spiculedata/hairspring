/* A pair that keeps one leader, with a planted bug, and the test that looks for it (experimental), run by tests/qemu_faults.py.
 *   node <0|1> <own peer address> <other's peer address> [lease]
 *        One of two nodes. The leader says so to the other every BEAT ms over the peer network. Node 0 leads when it
 *        has not heard a leader for WAIT ms, node 1 when it has not heard node 0 at all for longer: a few lost words do no harm. A node that was stopped or held up for GAP ms no longer trusts what it knew: it follows, and waits
 *        again. So one that is started again or was paused does no harm.
 *        THE BUG: a leader that no longer reaches the other one goes on leading. With `lease` it is mended: it leads only as long
 *        as it hears the other. The bug needs both nodes to run while the link between them is cut.
 *        It prints `leads <ms>` and `follows <ms>` at each change, and answers questions on port ASK on all its addresses.
 *   watch <address of 0> <address of 1> <ms>
 *        Asks 0, then 1, then 0 again, for that long. All three saying "I lead" within ROUND ms means two leaders at one moment, because
 *        a node that has stopped leading needs at least WAIT ms to lead again. Prints `two leaders` and ends with 1, or `one leader
 *        at most, <rounds with one> of <rounds>` and ends with 0; 3 when nobody ever led.
 *   beacon <address>
 *        Sends that address a datagram every 2 ms.
 *   gaps <ms>
 *        Listens to a beacon for that long and prints `gap <from> <to>`, in ms of the clock that events have, for each time in which nothing
 *        came for more than 6 ms.
 *   numbers <address>
 *        Sends that address a datagram every 5 ms, with its number and the time.
 *   arrivals <ms>
 *        Listens to it for that long and prints `<number> <sent> <later>` for each that comes: when it was sent, and how much later it came. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <arpa/inet.h>
#include <errno.h>
#include <netinet/in.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

#define PEER 7000
#define ASK 7001
#define BEAT 20
#define GAP 60
#define WAIT 150 /* node 0; node 1 waits 100 ms more, so that they do not both start to lead */
#define ROUND 100
#define ANSWER 60

static long long now_ms(void)
{
	struct timespec ts;

	(void)clock_gettime(CLOCK_MONOTONIC, &ts);
	return (long long)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
}

static struct sockaddr_in at(const char *ip, int port)
{
	struct sockaddr_in a;

	memset(&a, 0, sizeof(a));
	a.sin_family = AF_INET;
	a.sin_port = htons((unsigned short)port);
	if (ip != NULL && inet_pton(AF_INET, ip, &a.sin_addr) != 1)
		exit(2);
	return a;
}

static int udp(const char *ip, int port)
{
	struct sockaddr_in a = at(ip, port);
	int fd = socket(AF_INET, SOCK_DGRAM | SOCK_NONBLOCK, 0);

	if (fd < 0 || bind(fd, (struct sockaddr *)&a, sizeof(a)) != 0)
		exit(2);
	return fd;
}

__attribute__((noreturn)) static void node(int id, const char *own, const char *other, int lease)
{
	struct sockaddr_in to = at(other, PEER);
	struct pollfd pf[2] = {{udp(own, PEER), POLLIN, 0}, {udp(NULL, ASK), POLLIN, 0}};
	const int wait = WAIT + 100 * id;
	long long looked = now_ms();
	long long heard = looked;    /* one to follow */
	long long answered = looked; /* the other node, whatever it is */
	long long said = 0;
	int lead = 0;
	int told = 0;

	for (;;) {
		struct sockaddr_in from;
		socklen_t n = sizeof(from);
		long long now;
		char c[16];
		ssize_t got;

		(void)poll(pf, 2, 5);
		now = now_ms();
		if (now - looked > GAP) {
			lead = 0;
			heard = answered = now;
		}
		looked = now;
		while (recv(pf[0].fd, c, 1, 0) == 1) {
			answered = now;
			if (c[0] == 'L' || id == 1) /* node 1 also waits for a node 0 that has just come back and does not lead yet */
				heard = now;
			if (c[0] == 'L' && id == 1) /* two leaders that hear each other again: node 0 stays */
				lead = 0;
		}
		if (lease && lead && now - answered > wait / 2)
			lead = 0;
		if (!lead && now - heard > wait && (!lease || now - answered < wait / 2))
			lead = 1;
		if (lead != told) {
			told = lead;
			printf("%s %lld\n", lead ? "leads" : "follows", now);
			(void)fflush(stdout);
		}
		if (now - said >= BEAT) {
			said = now;
			(void)sendto(pf[0].fd, lead ? "L" : "f", 1, 0, (struct sockaddr *)&to, sizeof(to));
		}
		while ((got = recvfrom(pf[1].fd, c, sizeof(c) - 1, 0, (struct sockaddr *)&from, &n)) > 0) {
			c[got] = lead ? 'L' : 'f'; /* the question's number, and the answer */
			(void)sendto(pf[1].fd, c, (size_t)got + 1, 0, (struct sockaddr *)&from, n);
			n = sizeof(from);
		}
	}
}

/* 1 it leads, 0 it does not, -1 no answer in time. */
static int ask(int fd, const char *ip)
{
	static unsigned nr;
	struct sockaddr_in to = at(ip, ASK);
	struct pollfd pf = {fd, POLLIN, 0};
	long long end = now_ms() + ANSWER;
	long long left;
	char want[16];
	char c[16];

	(void)snprintf(want, sizeof(want), "%08u", ++nr);
	(void)sendto(fd, want, 8, 0, (struct sockaddr *)&to, sizeof(to));
	while ((left = end - now_ms()) > 0) {
		(void)poll(&pf, 1, (int)left);
		while (recv(fd, c, sizeof(c), 0) == 9)
			if (memcmp(c, want, 8) == 0)
				return c[8] == 'L';
	}
	return -1;
}

static int watch(const char *a, const char *b, int ms)
{
	struct timespec nap = {0, 10000000};
	int fd = udp(NULL, 0);
	long long start = now_ms();
	int rounds = 0;
	int led = 0;

	while (now_ms() < start + ms) {
		long long t = now_ms();
		int first = ask(fd, a);
		int second = ask(fd, b);
		int third = ask(fd, a);

		if (first == 1 && second == 1 && third == 1 && now_ms() - t < ROUND) {
			printf("two leaders\n");
			return 1;
		}
		rounds++;
		led += first == 1 || second == 1;
		(void)nanosleep(&nap, NULL);
	}
	printf("one leader at most, %d of %d\n", led, rounds);
	return led > 0 ? 0 : 3;
}

__attribute__((noreturn)) static void beacon(const char *ip)
{
	struct sockaddr_in to = at(ip, ASK);
	struct timespec nap = {0, 2000000};
	int fd = udp(NULL, 0);

	for (;;) {
		(void)sendto(fd, "b", 1, 0, (struct sockaddr *)&to, sizeof(to));
		(void)nanosleep(&nap, NULL);
	}
}

__attribute__((noreturn)) static void numbers(const char *ip)
{
	struct sockaddr_in to = at(ip, ASK);
	struct timespec nap = {0, 5000000};
	int fd = udp(NULL, 0);
	unsigned nr = 0;
	char c[40];

	for (;;) {
		int n = snprintf(c, sizeof(c), "%u %lld", ++nr, now_ms());

		(void)sendto(fd, c, (size_t)n, 0, (struct sockaddr *)&to, sizeof(to));
		(void)nanosleep(&nap, NULL);
	}
}

static int arrivals(int ms)
{
	struct pollfd pf = {udp(NULL, ASK), POLLIN, 0};
	long long start = now_ms();
	char c[41];
	ssize_t n;

	while (now_ms() < start + ms) {
		if (poll(&pf, 1, 100) <= 0)
			continue;
		while ((n = recv(pf.fd, c, sizeof(c) - 1, 0)) > 0) {
			unsigned nr;
			long long sent;

			c[n] = '\0';
			if (sscanf(c, "%u %lld", &nr, &sent) == 2)
				printf("%u %lld %lld\n", nr, sent, now_ms() - sent);
		}
		(void)fflush(stdout);
	}
	return 0;
}

static int gaps(int ms)
{
	struct pollfd pf = {udp(NULL, ASK), POLLIN, 0};
	long long start = now_ms();
	long long last = start;
	char c[4];

	while (now_ms() < start + ms) {
		if (poll(&pf, 1, 100) <= 0)
			continue;
		while (recv(pf.fd, c, sizeof(c), 0) == 1)
			;
		if (now_ms() - last > 6)
			printf("gap %lld %lld\n", last, now_ms());
		last = now_ms();
	}
	return 0;
}

int main(int argc, char **argv)
{
	if ((argc == 5 || (argc == 6 && strcmp(argv[5], "lease") == 0)) && strcmp(argv[1], "node") == 0)
		node(atoi(argv[2]) != 0, argv[3], argv[4], argc == 6);
	if (argc == 5 && strcmp(argv[1], "watch") == 0)
		return watch(argv[2], argv[3], atoi(argv[4]));
	if (argc == 3 && strcmp(argv[1], "beacon") == 0)
		beacon(argv[2]);
	if (argc == 3 && strcmp(argv[1], "numbers") == 0)
		numbers(argv[2]);
	if (argc == 3 && strcmp(argv[1], "arrivals") == 0)
		return arrivals(atoi(argv[2]));
	if (argc == 3 && strcmp(argv[1], "gaps") == 0)
		return gaps(atoi(argv[2]));
	return 2;
}
