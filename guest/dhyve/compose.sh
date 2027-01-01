# What the Compose part of the guest image is made of (experimental). Read by build_image.sh and build_kit.sh; not run by itself.
# shellcheck shell=sh disable=SC2034

# hs-supervise: its sources in src/, and the switches that hs-launch is built without.
SUPERVISE_SOURCES="hs_supervise.c hs_plan.c hs_compose.c hs_faults.c hs_fault_run.c hs_fault_do.c hs_box.c hs_filter.c hs_net.c hs_copy.c hs_rng.c hs_frame.c hs_args.c hs_root.c hs_tree.c
hs_ready.c hs_fields.c hs_console.c hs_pump.c hs_oom.c hs_ready_run.c hs_autogroup.c hs_preempt.c hs_seedfile.c hsctl3_core.c hsctl3_real.c"
SUPERVISE_DEFS="-DHS_PREEMPT_SKIP -DHS_TREE_SHARED -DHS_FW_WIDE=4096"

# The modules of the pinned kernel (6.17.0-42.42), compressed as they are in the package: the kernel unpacks and checks them. The same
# six are in get_guest_image.sh, which has to work alone; tests/test_get_guest_image.sh compares the two.
MODULE_PINS="llc 24a1445066aee48aff644e17656e708ef96176361ae6f6517fa8ec830b9dec31
stp ba464f28b7f827707c25ef61dd519b4004d41410d4ff67ab7d51f16b5d92dcae
bridge 37b73d9a2d5ed1ca8534ba753c3c089ab1da89033b17cd6b69db93859f603957
veth b24349e6325f4638fbec2195bfc3d459859e693da9362f9e6cb56e83f9b84c38
overlay 095ebe3fc63fe49494336fde521a3c244c88f1a86a14e86c141f765684f322a8
sch_netem 015aa5a53f2b9fa8a5b25a8b4dd03a68b9d4195920224dd812307aea9d9810a9"
