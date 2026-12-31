/* The network of a Compose guest (experimental), over rtnetlink: one bridge for each network in the supervisor's own network
 * namespace, and one cable (a veth pair) for each service and network, with one end on the bridge and the other in the service.
 * Every name and hardware address is worked out from the numbers, so nothing is drawn at random. Linux only.
 *   bridge of network n          hsbr<n>     02:48:53:00:<n>:00
 *   cable, end at the bridge     hsv<m>n<n>  02:48:53:01:<n>:<m+2>
 *   cable, end in the service    eth<i>      02:48:53:02:<n>:<m+2>   (i counts the service's own networks)
 * All functions: 0, or -1 with errno set. */
#ifndef HS_NET_H
#define HS_NET_H

#include <sys/types.h>

int hs_net_bridge(int network);
/* Makes the cable of service m on network n and puts its far end, named eth<index>, in the network namespace of pid. */
int hs_net_cable(int network, int service, int index, pid_t pid);
/* Takes the bridge's end of a cable up or down. Down is a cut link: both ends lose their carrier. */
int hs_net_cable_set(int network, int service, int up);
/* Removes a cable, both ends, at once (without waiting for the service's namespace to go). */
int hs_net_cable_remove(int network, int service);
/* In the service: gives eth<index> its address and takes it up. */
int hs_net_address(int network, int service, int index);

#endif
