/* A stand-in server and client for the shell script in docs/experimental-dhyve-backend.md ("A server you cannot change"). The
 * QEMU test tests/qemu_ready_docs.py takes that script out of the document, puts these two in the place of `myserver` and `myclient`,
 * and runs it. They are for that test only and are not part of the guest kit.
 *
 *   doc-demo server --port N   listens on loopback, answers each connection with a number that counts the connections
 *   doc-demo client --port N --seed S   makes one connection, prints "client seed=S answer=K", exits 0
 *   doc-demo die               ends at once with exit status 3 (a server that fails to start)
 *
 * Build: x86_64-linux-musl-gcc -static -O2 -o doc-demo doc_demo.c */
#include <arpa/inet.h>
#include <errno.h>
#include <netinet/in.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static unsigned port_of(int argc, char **argv)
{
	int i;

	for (i = 2; i + 1 < argc; i++)
		if (strcmp(argv[i], "--port") == 0)
			return (unsigned)atoi(argv[i + 1]);
	return 0;
}

static int serve(unsigned port)
{
	struct sockaddr_in addr = { .sin_family = AF_INET, .sin_port = htons((unsigned short)port) };
	int one = 1;
	int l = socket(AF_INET, SOCK_STREAM, 0);
	unsigned count = 0;

	addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	setsockopt(l, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one));
	if (l < 0 || bind(l, (struct sockaddr *)&addr, sizeof(addr)) != 0 || listen(l, 8) != 0) {
		fprintf(stderr, "doc-demo: cannot listen: %s\n", strerror(errno));
		return 2;
	}
	for (;;) {
		char reply[16];
		int c = accept(l, NULL, NULL);

		if (c < 0)
			continue;
		snprintf(reply, sizeof(reply), "%u\n", ++count);
		if (write(c, reply, strlen(reply)) < 0)
			fputs("doc-demo: reply failed\n", stderr);
		close(c);
	}
}

static int client(unsigned port, const char *seed)
{
	struct sockaddr_in addr = { .sin_family = AF_INET, .sin_port = htons((unsigned short)port) };
	char answer[16] = "";
	int c = socket(AF_INET, SOCK_STREAM, 0);

	addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	if (c < 0 || connect(c, (struct sockaddr *)&addr, sizeof(addr)) != 0) {
		fprintf(stderr, "doc-demo: cannot connect: %s\n", strerror(errno));
		return 2;
	}
	if (read(c, answer, sizeof(answer) - 1) < 0)
		return 2;
	answer[strcspn(answer, "\n")] = '\0';
	printf("client seed=%s answer=%s\n", seed, answer);
	return 0;
}

int main(int argc, char **argv)
{
	const char *seed = "";
	int i;

	if (argc < 2)
		return 2;
	if (strcmp(argv[1], "die") == 0)
		return 3;
	for (i = 2; i + 1 < argc; i++)
		if (strcmp(argv[i], "--seed") == 0)
			seed = argv[i + 1];
	if (strcmp(argv[1], "server") == 0)
		return serve(port_of(argc, argv));
	if (strcmp(argv[1], "client") == 0)
		return client(port_of(argc, argv), seed);
	return 2;
}
