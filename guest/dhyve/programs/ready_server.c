/* An example of a program that is saved once it is ready, for the experimental ready mode (`checkpoint_at = "ready"`).
 *
 * It is a small server that keeps a counter. Its start-up (making the socket and starting the server thread) happens once, before
 * the machine is saved. After the save, each trial reads its seed and two client threads each add one to the counter ITERATIONS
 * times through the server, in two steps (get, then set), with a short wait between them that the seed decides. When the threads
 * are switched between the two steps an update is lost. It prints "counter=<n> expected=<m>" and exits 1 when updates were lost.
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
#define ITERATIONS 300
#define CLIENTS 2
#define MAX_WAIT 64u /* the longest wait between a get and a set, in loop turns: the window */
#define OUTSIDE 6000u /* the client's own work before each get, so the window is a small part of each turn */

static unsigned long g_counter; /* only the server thread touches it */
static int g_listener = -1;

static int fail(const char *what)
{
	fprintf(stderr, "ready-server: %s: %s\n", what, strerror(errno));
	return 2;
}

/* The server: one request on each connection, "get" or "set N", answered with a number or "ok". */
static void *serve(void *arg)
{
	(void)arg;
	for (;;) {
		char line[32];
		char reply[32];
		ssize_t n;
		int c = accept(g_listener, NULL, NULL);

		if (c < 0)
			continue;
		n = read(c, line, sizeof(line) - 1);
		if (n > 0) {
			line[n] = '\0';
			if (strncmp(line, "set ", 4) == 0) {
				g_counter = strtoul(line + 4, NULL, 10);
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

static void wait_a_little(unsigned turns)
{
	volatile unsigned w;

	for (w = 0; w < turns; w++) {
	}
}

static void *client(void *arg)
{
	unsigned state = (unsigned)(unsigned long)arg; /* each client's own random numbers, from the seed */
	unsigned i;

	for (i = 0; i < ITERATIONS; i++) {
		char request[32];
		unsigned long seen;

		wait_a_little(OUTSIDE);
		seen = ask("get");

		wait_a_little(rand_r(&state) % MAX_WAIT);
		snprintf(request, sizeof(request), "set %lu", seen + 1);
		ask(request);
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
	pthread_t server;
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
	if (pthread_create(&server, NULL, serve, NULL) != 0)
		return fail("start the server");

	if (say_ready() != 0 || read_seed(&seed) != 0)
		return 2;

	/* Each trial carries on from here with its own seed. */
	for (i = 0; i < CLIENTS; i++) {
		unsigned long start = (unsigned long)(seed + (unsigned long long)i * 7919u);

		if (pthread_create(&clients[i], NULL, client, (void *)start) != 0)
			return fail("start a client");
	}
	for (i = 0; i < CLIENTS; i++)
		pthread_join(clients[i], NULL);
	counter = ask("get");
	printf("counter=%lu expected=%lu\n", counter, expected);
	return counter == expected ? 0 : 1;
}
