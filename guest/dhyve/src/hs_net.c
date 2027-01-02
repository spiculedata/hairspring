#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "hs_net.h"

#include "hs_compose.h"

#include <errno.h>
#include <net/if.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <unistd.h>

#include <linux/ethtool.h>
#include <linux/if_bridge.h>
#include <linux/if_link.h>
#include <linux/netlink.h>
#include <linux/pkt_sched.h>
#include <linux/rtnetlink.h>
#include <linux/sockios.h>
#include <linux/veth.h>

typedef struct {
	struct nlmsghdr h;
	char body[1024];
} request;

static void begin(request *r, int type, int flags, const void *fixed, size_t n)
{
	memset(r, 0, sizeof(*r));
	r->h.nlmsg_type = (unsigned short)type;
	r->h.nlmsg_flags = (unsigned short)(NLM_F_REQUEST | NLM_F_ACK | flags);
	r->h.nlmsg_seq = 1;
	r->h.nlmsg_len = (unsigned)NLMSG_LENGTH(n);
	memcpy(NLMSG_DATA(&r->h), fixed, n);
}

/* The bodies here are small and of known size: a request that did not fit would be an error of this file. */
static struct rtattr *put(request *r, int type, const void *data, size_t n)
{
	struct rtattr *a = (struct rtattr *)((char *)r + NLMSG_ALIGN(r->h.nlmsg_len));

	if (NLMSG_ALIGN(r->h.nlmsg_len) + RTA_SPACE(n) > sizeof(*r))
		_exit(125);
	a->rta_type = (unsigned short)type;
	a->rta_len = (unsigned short)RTA_LENGTH(n);
	if (n > 0)
		memcpy(RTA_DATA(a), data, n);
	r->h.nlmsg_len = (unsigned)(NLMSG_ALIGN(r->h.nlmsg_len) + RTA_ALIGN(a->rta_len));
	return a;
}

static void end_nest(request *r, struct rtattr *a)
{
	a->rta_len = (unsigned short)((char *)r + r->h.nlmsg_len - (char *)a);
}

/* Sends the request in the caller's network namespace and waits for the kernel's answer. */
static int talk(request *r)
{
	struct sockaddr_nl to;
	char buf[4096];
	int fd = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_ROUTE);
	int err = 0;
	ssize_t n;

	if (fd < 0)
		return -1;
	memset(&to, 0, sizeof(to));
	to.nl_family = AF_NETLINK;
	if (sendto(fd, r, r->h.nlmsg_len, 0, (struct sockaddr *)&to, sizeof(to)) < 0) {
		err = errno;
	} else {
		do {
			n = recv(fd, buf, sizeof(buf), 0);
		} while (n < 0 && errno == EINTR);
		if (n < 0) {
			err = errno;
		} else {
			struct nlmsghdr h;
			int code;

			if ((size_t)n < sizeof(h) + sizeof(code)) {
				err = EPROTO;
			} else {
				memcpy(&h, buf, sizeof(h));
				memcpy(&code, buf + NLMSG_HDRLEN, sizeof(code));
				err = h.nlmsg_type == NLMSG_ERROR ? -code : EPROTO;
			}
		}
	}
	(void)close(fd);
	errno = err;
	return err == 0 ? 0 : -1;
}

static void address_of(unsigned char mac[6], int kind, int network, int last)
{
	mac[0] = 0x02;
	mac[1] = 0x48;
	mac[2] = 0x53;
	mac[3] = (unsigned char)kind;
	mac[4] = (unsigned char)network;
	mac[5] = (unsigned char)last;
}

static void bridge_name(char *out, int network)
{
	(void)snprintf(out, IFNAMSIZ, "hsbr%u", (unsigned)network & 0xffu);
}

static void cable_name(char *out, int network, int service)
{
	(void)snprintf(out, IFNAMSIZ, "hsv%un%u", (unsigned)service & 0xffu, (unsigned)network & 0xffu);
}

int hs_net_bridge(int network)
{
	struct ifinfomsg ifi;
	unsigned char mac[6];
	char name[IFNAMSIZ];
	struct rtattr *info;
	struct rtattr *data;
	uint8_t zero8 = 0;
	uint32_t zero32 = 0;
	request r;

	memset(&ifi, 0, sizeof(ifi));
	ifi.ifi_flags = IFF_UP;
	ifi.ifi_change = IFF_UP;
	begin(&r, RTM_NEWLINK, NLM_F_CREATE | NLM_F_EXCL, &ifi, sizeof(ifi));
	bridge_name(name, network);
	address_of(mac, 0, network, 0);
	put(&r, IFLA_IFNAME, name, strlen(name) + 1);
	put(&r, IFLA_ADDRESS, mac, sizeof(mac));
	info = put(&r, IFLA_LINKINFO, NULL, 0);
	put(&r, IFLA_INFO_KIND, "bridge", 6);
	data = put(&r, IFLA_INFO_DATA, NULL, 0);
	/* No spanning tree and no wait before a port forwards; no multicast queries, which would be one more timer. */
	put(&r, IFLA_BR_STP_STATE, &zero32, sizeof(zero32));
	put(&r, IFLA_BR_FORWARD_DELAY, &zero32, sizeof(zero32));
	put(&r, IFLA_BR_MCAST_SNOOPING, &zero8, sizeof(zero8));
	end_nest(&r, data);
	end_nest(&r, info);
	return talk(&r);
}

int hs_net_cable(int network, int service, int index, pid_t pid)
{
	struct ifinfomsg ifi;
	unsigned char mac[6];
	char name[IFNAMSIZ];
	struct rtattr *info;
	struct rtattr *data;
	struct rtattr *peer;
	uint32_t master;
	uint32_t in_pid = (uint32_t)pid;
	request r;

	bridge_name(name, network);
	master = if_nametoindex(name);
	if (master == 0)
		return -1;
	memset(&ifi, 0, sizeof(ifi));
	ifi.ifi_flags = IFF_UP;
	ifi.ifi_change = IFF_UP;
	begin(&r, RTM_NEWLINK, NLM_F_CREATE | NLM_F_EXCL, &ifi, sizeof(ifi));
	cable_name(name, network, service);
	address_of(mac, 1, network, HS_HOST_OF(service));
	put(&r, IFLA_IFNAME, name, strlen(name) + 1);
	put(&r, IFLA_ADDRESS, mac, sizeof(mac));
	put(&r, IFLA_MASTER, &master, sizeof(master));
	info = put(&r, IFLA_LINKINFO, NULL, 0);
	put(&r, IFLA_INFO_KIND, "veth", 4);
	data = put(&r, IFLA_INFO_DATA, NULL, 0);
	memset(&ifi, 0, sizeof(ifi));
	peer = put(&r, VETH_INFO_PEER, &ifi, sizeof(ifi));
	(void)snprintf(name, sizeof(name), "eth%u", (unsigned)index & 0xffu);
	address_of(mac, 2, network, HS_HOST_OF(service));
	put(&r, IFLA_IFNAME, name, strlen(name) + 1);
	put(&r, IFLA_ADDRESS, mac, sizeof(mac));
	put(&r, IFLA_NET_NS_PID, &in_pid, sizeof(in_pid));
	end_nest(&r, peer);
	end_nest(&r, data);
	end_nest(&r, info);
	return talk(&r);
}

/* Plugs the bridge's end of a cable into its bridge, or takes it out. */
static int plug(int ifindex, uint32_t bridge)
{
	struct ifinfomsg ifi;
	request r;

	memset(&ifi, 0, sizeof(ifi));
	ifi.ifi_index = ifindex;
	begin(&r, RTM_NEWLINK, 0, &ifi, sizeof(ifi));
	put(&r, IFLA_MASTER, &bridge, sizeof(bridge));
	return talk(&r);
}

/* The kernel tells the rest of itself that a cable is up in its own time. Until then the bridge keeps the port shut and
 * packets to the service are dropped. Asking for the state of the link makes it do that now. */
static int settle(const char *name)
{
	struct ethtool_value v;
	struct ifreq ifr;
	int fd = socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0);
	int rc;
	int e;

	if (fd < 0)
		return -1;
	memset(&v, 0, sizeof(v));
	memset(&ifr, 0, sizeof(ifr));
	v.cmd = ETHTOOL_GLINK;
	(void)snprintf(ifr.ifr_name, sizeof(ifr.ifr_name), "%s", name);
	ifr.ifr_data = (char *)&v;
	rc = ioctl(fd, SIOCETHTOOL, &ifr);
	e = errno;
	(void)close(fd);
	errno = e;
	return rc;
}

int hs_net_cable_set(int network, int service, int up)
{
	char name[IFNAMSIZ];
	unsigned cable;
	unsigned bridge;

	cable_name(name, network, service);
	cable = if_nametoindex(name);
	if (cable == 0)
		return -1;
	if (!up)
		return plug((int)cable, 0);
	if (settle(name) != 0)
		return -1;
	bridge_name(name, network);
	bridge = if_nametoindex(name);
	return bridge == 0 ? -1 : plug((int)cable, bridge);
}

int hs_net_cable_remove(int network, int service)
{
	struct ifinfomsg ifi;
	char name[IFNAMSIZ];
	request r;

	cable_name(name, network, service);
	memset(&ifi, 0, sizeof(ifi));
	ifi.ifi_index = (int)if_nametoindex(name);
	if (ifi.ifi_index == 0)
		return errno == ENODEV ? 0 : -1; /* it went with the service's namespace */
	begin(&r, RTM_DELLINK, 0, &ifi, sizeof(ifi));
	return talk(&r) == 0 || errno == ENODEV ? 0 : -1;
}

int hs_net_address(int network, int service, int index)
{
	struct ifinfomsg ifi;
	struct ifaddrmsg ifa;
	unsigned char ip[4] = {10, 77, (unsigned char)network, (unsigned char)HS_HOST_OF(service)};
	unsigned char all[4] = {10, 77, (unsigned char)network, 255};
	char name[IFNAMSIZ];
	unsigned ifindex;
	request r;

	(void)snprintf(name, sizeof(name), "eth%u", (unsigned)index & 0xffu);
	ifindex = if_nametoindex(name);
	if (ifindex == 0)
		return -1;
	memset(&ifa, 0, sizeof(ifa));
	ifa.ifa_family = AF_INET;
	ifa.ifa_prefixlen = 24;
	ifa.ifa_index = ifindex;
	begin(&r, RTM_NEWADDR, NLM_F_CREATE | NLM_F_EXCL, &ifa, sizeof(ifa));
	put(&r, IFA_LOCAL, ip, sizeof(ip));
	put(&r, IFA_ADDRESS, ip, sizeof(ip));
	put(&r, IFA_BROADCAST, all, sizeof(all));
	if (talk(&r) != 0)
		return -1;
	memset(&ifi, 0, sizeof(ifi));
	ifi.ifi_index = (int)ifindex;
	ifi.ifi_flags = IFF_UP;
	ifi.ifi_change = IFF_UP;
	begin(&r, RTM_NEWLINK, 0, &ifi, sizeof(ifi));
	return talk(&r);
}

/* The bridge's own VLANs, which never leave it, with a VLAN of its own for what each side sends. A port gets what is sent in the VLANs
 * that it is a member of, without a tag: the first side is in those of itself and of `both`, and so on. */
enum { VLAN_BOTH = 10, VLAN_FIRST = 20, VLAN_SECOND = 30 };

static int vlan(unsigned cable, int type, int id, int flags)
{
	struct ifinfomsg ifi;
	struct bridge_vlan_info v;
	struct rtattr *spec;
	request r;

	memset(&ifi, 0, sizeof(ifi));
	ifi.ifi_family = AF_BRIDGE;
	ifi.ifi_index = (int)cable;
	memset(&v, 0, sizeof(v));
	v.vid = (uint16_t)id;
	v.flags = (uint16_t)flags;
	begin(&r, type, 0, &ifi, sizeof(ifi));
	spec = put(&r, IFLA_AF_SPEC, NULL, 0);
	put(&r, IFLA_BRIDGE_VLAN_INFO, &v, sizeof(v));
	end_nest(&r, spec);
	return talk(&r);
}

int hs_net_side(int network, int service, hs_side side)
{
	static const int SENDS[] = {VLAN_BOTH, VLAN_FIRST, VLAN_SECOND};
	char name[IFNAMSIZ];
	unsigned cable;
	size_t i;

	cable_name(name, network, service);
	cable = if_nametoindex(name);
	if (cable == 0)
		return -1;
	for (i = 0; i < sizeof(SENDS) / sizeof(SENDS[0]); i++) {
		int gets = side == HS_SIDE_BOTH || i == HS_SIDE_BOTH || i == (size_t)side;
		int own = i == (size_t)side ? BRIDGE_VLAN_INFO_PVID : 0;

		if (vlan(cable, gets ? RTM_SETLINK : RTM_DELLINK, SENDS[i], gets ? BRIDGE_VLAN_INFO_UNTAGGED | own : 0) != 0)
			return -1;
	}
	return 0;
}

static int set_bridge(int network, int what, uint16_t to, size_t size)
{
	struct ifinfomsg ifi;
	struct rtattr *info;
	struct rtattr *data;
	uint8_t to8 = (uint8_t)to;
	char name[IFNAMSIZ];
	request r;

	bridge_name(name, network);
	memset(&ifi, 0, sizeof(ifi));
	ifi.ifi_index = (int)if_nametoindex(name);
	if (ifi.ifi_index == 0)
		return -1;
	begin(&r, RTM_NEWLINK, 0, &ifi, sizeof(ifi));
	info = put(&r, IFLA_LINKINFO, NULL, 0);
	put(&r, IFLA_INFO_KIND, "bridge", 6);
	data = put(&r, IFLA_INFO_DATA, NULL, 0);
	put(&r, what, size == 1 ? (const void *)&to8 : &to, size);
	end_nest(&r, data);
	end_nest(&r, info);
	return talk(&r);
}

int hs_net_split(int network, int on)
{
	/* without a VLAN for new ports: one without a side is shut, and the sides that are there keep theirs */
	if (on && set_bridge(network, IFLA_BR_VLAN_DEFAULT_PVID, 0, 2) != 0)
		return -1;
	return set_bridge(network, IFLA_BR_VLAN_FILTERING, on != 0, 1);
}

/* TCA_NETEM_PRNG_SEED. The build's headers can be older than the guest's kernel. */
#define NETEM_SEED 14

int hs_net_cable_shape(int network, int service, uint32_t delay_us, uint32_t permille, uint64_t seed)
{
	struct tcmsg t;
	struct tc_netem_qopt opt;
	int64_t delay_ns = (int64_t)delay_us * 1000;
	char name[IFNAMSIZ];
	struct rtattr *options;
	unsigned cable;
	request r;

	cable_name(name, network, service);
	cable = if_nametoindex(name);
	if (cable == 0)
		return -1;
	memset(&t, 0, sizeof(t));
	t.tcm_ifindex = (int)cable;
	t.tcm_parent = TC_H_ROOT;
	t.tcm_handle = 0x10000; /* 1:, by which the kernel changes the one that is there and keeps its packets */
	memset(&opt, 0, sizeof(opt));
	opt.limit = 10000; /* packets under way at once */
	opt.loss = permille * (UINT32_MAX / 1000);
	begin(&r, RTM_NEWQDISC, NLM_F_CREATE | NLM_F_REPLACE, &t, sizeof(t));
	put(&r, TCA_KIND, "netem", 6);
	options = put(&r, TCA_OPTIONS, &opt, sizeof(opt));
	put(&r, TCA_NETEM_LATENCY64, &delay_ns, sizeof(delay_ns));
	if (permille != 0)
		put(&r, NETEM_SEED, &seed, sizeof(seed));
	end_nest(&r, options);
	return talk(&r);
}
