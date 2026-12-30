/* An example of a program that is saved once it is ready, for the experimental ready mode (`checkpoint_at = "ready"`).
 *
 * It is a small server that keeps a counter. Its start-up (making the socket and starting two server threads) happens once, before
 * the machine is saved. After the save, each trial reads its seed and two client threads each send ITERATIONS requests "add",
 * and a server thread answers each by reading the counter, waiting a little (for a time the seed decides) and writing the counter
 * back one higher. The server does that without a lock, so when a thread is switched inside that short wait, and the other server
 * thread adds meanwhile, an update is lost. The wait is a small part of each turn, so some seeds lose an update and some do not.
 * It prints "counter=<n> expected=<m>" and exits 1 when updates were lost.
 *
 * The three things a program does in this mode are in main(): say_ready(), read_seed() and use of the seed.
 *
 * Build it as a static Linux x86-64 program, for example
 *   x86_64-linux-musl-gcc -static -O2 -pthread -o ready-server ready_server.c
 * The setting `checkpoint_at` has not been run on a machine with this program. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

#ifndef READY_PATH
#define READY_PATH "/dev/hs/ready" /* the guest makes these two in the program's own /dev */
#endif
#ifndef SEED_PATH
#define SEED_PATH "/dev/hs/seed"
#endif
#define SOCKET_PATH "/tmp/counter.sock"
#ifndef ITERATIONS
#define ITERATIONS 250
#endif
#ifndef SERVERS
#define SERVERS 2
#endif
#ifndef CLIENTS
#define CLIENTS 2
#endif
#ifndef MAX_WAIT
#define MAX_WAIT 400u
#endif /* the longest wait between the read and the write of the counter, in loop turns: the window */
#ifndef OUTSIDE
#define OUTSIDE 1000u
#endif /* the client's own work before each request, so the window is a small part of each turn */

static unsigned long g_counter; /* the server threads add to it without a lock, on purpose: that is the planted fault */
static int g_listener = -1;

static int fail(const char *what)
{
	fprintf(stderr, "ready-server: %s: %s\n", what, strerror(errno));
	return 2;
}

static volatile int g_seeded; /* set when the seed has been read; the server threads take their own numbers from it */
static volatile unsigned long long g_seed;

static void wait_a_little(unsigned turns)
{
	volatile unsigned w;

	for (w = 0; w < turns; w++) {
	}
}

/* The server: one request on each connection, "add" (answered with "ok") or anything else (answered with the counter). Two threads
 * run this loop. */
static void *serve(void *arg)
{
	unsigned state = (unsigned)(unsigned long)arg;
	int has_state = 0;

	for (;;) {
		char line[32];
		char reply[32];
		ssize_t n;
		int c = accept(g_listener, NULL, NULL);

		if (c < 0)
			continue;
		if (!has_state && g_seeded) { /* the numbers each server thread draws, from the seed */
			state += (unsigned)g_seed;
			has_state = 1;
		}
		n = read(c, line, sizeof(line) - 1);
		if (n > 0) {
			line[n] = '\0';
			if (strncmp(line, "add", 3) == 0) {
				unsigned long seen = g_counter; /* read ... */

				wait_a_little(rand_r(&state) % MAX_WAIT); /* ... a short wait ... */
				g_counter = seen + 1; /* ... write back: no lock, so another thread's add in between is lost */
				snprintf(reply, sizeof(reply), "ok\n");
			} else {
				snprintf(reply, sizeof(reply), "%lu\n", g_counter);
			}
			if (write(c, reply, strlen(reply)) < 0)
				fputs("ready-server: reply failed\n", stderr);
		}
		close(c);
	}
	return NULL;
}

/* Sends one request and returns the number in the answer (0 for "ok"). */
static unsigned long ask(const char *request)
{
	struct sockaddr_un addr = { .sun_family = AF_UNIX };
	char answer[32] = "0";
	int c = socket(AF_UNIX, SOCK_STREAM, 0);

	strncpy(addr.sun_path, SOCKET_PATH, sizeof(addr.sun_path) - 1);
	if (c < 0 || connect(c, (struct sockaddr *)&addr, sizeof(addr)) != 0) {
		fprintf(stderr, "ready-server: cannot reach the server: %s\n", strerror(errno));
		exit(2);
	}
	if (write(c, request, strlen(request)) < 0 || read(c, answer, sizeof(answer) - 1) < 0)
		fprintf(stderr, "ready-server: request failed: %s\n", strerror(errno));
	close(c);
	return strtoul(answer, NULL, 10);
}

static void *client(void *arg)
{
	unsigned i;

	(void)arg;
	for (i = 0; i < ITERATIONS; i++) {
		wait_a_little(OUTSIDE); /* the client's own work between requests */
		ask("add");
	}
	return NULL;
}

/* Line 1 of 3: tell the guest the program is ready. The machine is saved when the line is read. Once, with a new line. */
static int say_ready(void)
{
	int fd = open(READY_PATH, O_WRONLY);

	if (fd < 0 || write(fd, "ready\n", 6) != 6)
		return fail("say ready");
	return close(fd) == 0 ? 0 : fail("say ready");
}

/* Line 2 of 3: read the seed. Only after `ready`: the seed does not exist before the machine is saved, and the read waits for
 * the trial to start. The seed is given once, so the program keeps it. */
static int read_seed(unsigned long long *seed)
{
	char text[32] = "";
	int fd = open(SEED_PATH, O_RDONLY);
	ssize_t n;

	if (fd < 0)
		return fail("open the seed");
	n = read(fd, text, sizeof(text) - 1);
	close(fd);
	if (n <= 0)
		return fail("read the seed");
	*seed = strtoull(text, NULL, 10); /* line 3 of 3: the seed is a number; use it */
	return 0;
}

int main(void)
{
	struct sockaddr_un addr = { .sun_family = AF_UNIX };
	pthread_t servers[SERVERS];
	pthread_t clients[CLIENTS];
	unsigned long long seed;
	unsigned long expected = (unsigned long)CLIENTS * ITERATIONS;
	unsigned long counter;
	int i;

	/* The start-up: done once, before the save. */
	unlink(SOCKET_PATH);
	g_listener = socket(AF_UNIX, SOCK_STREAM, 0);
	strncpy(addr.sun_path, SOCKET_PATH, sizeof(addr.sun_path) - 1);
	if (g_listener < 0 || bind(g_listener, (struct sockaddr *)&addr, sizeof(addr)) != 0 || listen(g_listener, 16) != 0)
		return fail("listen");
	for (i = 0; i < SERVERS; i++)
		if (pthread_create(&servers[i], NULL, serve, (void *)(unsigned long)(i * 7919)) != 0)
			return fail("start a server thread");

	if (say_ready() != 0 || read_seed(&seed) != 0)
		return 2;

	/* Each trial carries on from here with its own seed. */
	g_seed = seed;
	g_seeded = 1;
	for (i = 0; i < CLIENTS; i++)
		if (pthread_create(&clients[i], NULL, client, NULL) != 0)
			return fail("start a client");
	for (i = 0; i < CLIENTS; i++)
		pthread_join(clients[i], NULL);
	counter = ask("get");
	printf("counter=%lu expected=%lu\n", counter, expected);
	return counter == expected ? 0 : 1;
}
