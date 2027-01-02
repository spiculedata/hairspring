/* The network of a Compose guest (experimental), over rtnetlink: one bridge for each network in the supervisor's own network
 * namespace, and one cable (a veth pair) for each service and network, with one end on the bridge and the other in the service.
 * Every name and hardware address is worked out from the numbers, so nothing is drawn at random. Linux only.
 *   bridge of network n          hsbr<n>     02:48:53:00:<n>:00
 *   cable, end at the bridge     hsv<m>n<n>  02:48:53:01:<n>:<m+2>
 *   cable, end in the service    eth<i>      02:48:53:02:<n>:<m+2>   (i counts the service's own networks)
 * All functions: 0, or -1 with errno set. */
#ifndef HS_NET_H
#define HS_NET_H

#include <stdint.h>
#include <sys/types.h>

int hs_net_bridge(int network);
/* Makes the cable of service m on network n and puts its far end, named eth<index>, in the network namespace of pid. */
int hs_net_cable(int network, int service, int index, pid_t pid);
/* Cuts a cable or heals it: its end is taken out of the bridge, so that nothing passes either way, or put back. A new cable
 * must be healed once, when the service's end is up: the kernel may take a second to use it otherwise. Both act at once, and
 * the service still sees its cable, as with a switch that fails far away. Other ways were tried in QEMU and do not hold: with the interface
 * down, the bridge hears late that it is back (cuts of 5 ms to 1 s ran together into one of 2.8 s); a port that is set to
 * `blocking` is opened again by the bridge at once, and one set to `disabled` when the news of a new cable reaches it. Fails with ENODEV when
 * there is no such cable. */
int hs_net_cable_set(int network, int service, int up);
/* What happens to packets on their way to the service (not to those that it sends): each comes delay_us later, and of a thousand about
 * `permille` are dropped, chosen by `seed` alone. Both 0 is a cable as it was. Packets that are under way when this changes still arrive, so those
 * sent after the end of a delay can overtake them. ENODEV as above. Needs sch_netem of a kernel of 6.7 or later: an older one would
 * drop packets by its own random numbers. */
int hs_net_cable_shape(int network, int service, uint32_t delay_us, uint32_t permille, uint64_t seed);
/* What may reach what on a bridge while it is split: nothing passes between HS_SIDE_FIRST and HS_SIDE_SECOND, and a port of HS_SIDE_BOTH
 * reaches every other. hs_net_side says it of one cable that is in the bridge (ENODEV: there is none), and hs_net_split turns it on or off
 * for the whole bridge in one step. While it is on, a cable that is put into the bridge passes nothing until it has its side. */
typedef enum { HS_SIDE_BOTH, HS_SIDE_FIRST, HS_SIDE_SECOND } hs_side;
int hs_net_side(int network, int service, hs_side side);
int hs_net_split(int network, int on);
/* Removes a cable, both ends, at once (without waiting for the service's namespace to go). */
int hs_net_cable_remove(int network, int service);
/* In the service: gives eth<index> its address and takes it up. */
int hs_net_address(int network, int service, int index);

#endif
