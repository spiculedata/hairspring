# Third-party code in the dhyve patch

Experimental, not covered by the support matrix, no results published.

The patch in `packaging/dhyve/patches/` takes the FreeBSD 15.2-RELEASE source to **our port of dhyve**. It is a port of
someone else's work, not their release and not endorsed by them. The authors of dhyve have not reviewed it, and it must not be
called dhyve.

## Credit

**dhyve** is a fork of FreeBSD's bhyve for deterministic execution, by Peter Graugaard (@pgraug) and Nicholas Kristiansen
(@nickzltk) at the Technical University of Denmark (DTU). Source: <https://github.com/pgraug/dhyve-src>, commit
`55d90e06afefb158f68e6bbb6a7124f5f8c6af68`. It is published under the BSD 2-Clause licence. Its files carry
`SPDX-License-Identifier: BSD-2-Clause` and "Copyright (c) 2026 dhyve contributors". Those notices are kept, unchanged, in every
file the patch adds, and the licence text is reproduced here as the licence requires.

Most of the patch is their code. The 29 files it adds are the dhyve files, byte for byte. Of the 50 FreeBSD files it modifies,
25 are dhyve's modified file unchanged, and 25 are dhyve's changes merged by us into the 15.2 version of the file (four of
those, `vmx.c`, `vmx.h`, `vlapic.c` and `uart_backend.c`, also carry our own three earlier changes).

**FreeBSD** (the base system source) is under the licences in its own file headers; every file the patch modifies keeps its own
header and its copyright holders (NetApp, Inc.; Neel Natu; Tycho Nightingale; Joyent, Inc.; the Regents of the University of
California; and the others named in those headers). The patch changes no FreeBSD notice.

**Our changes** (Spicule Inc.) are under BSD-2-Clause, Copyright (c) 2026 Spicule Inc.; the text is
`patches/LICENSE-BSD-2-Clause.txt`. We have not put our name into the file headers.

## dhyve licence text

Reproduced from the `LICENSE` file of dhyve-src at the commit above:

    BSD 2-Clause License

    Copyright (c) 2026, dhyve contributors

    Redistribution and use in source and binary forms, with or without
    modification, are permitted provided that the following conditions are met:

    1. Redistributions of source code must retain the above copyright notice, this
       list of conditions and the following disclaimer.

    2. Redistributions in binary form must reproduce the above copyright notice,
       this list of conditions and the following disclaimer in the documentation
       and/or other materials provided with the distribution.

    THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
    AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
    IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
    DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
    FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
    DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
    SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
    CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
    OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
    OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

## Every file in the patch

Origin is compared with dhyve-src at the commit above. "Same bytes" means the file in our port is identical to that one.
The licence column is the SPDX tag in the file, or what the header says where there is no tag.

| File | Added or modified | Origin | Licence |
| --- | --- | --- | --- |
| `lib/libvmmapi/Makefile` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | no tag and no header; a FreeBSD makefile, see note 4 |
| `lib/libvmmapi/amd64/vmmapi_machdep.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `lib/libvmmapi/dhyve_klog.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `lib/libvmmapi/machine/vmm.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | no tag and no header; covered by the dhyve-src LICENSE (BSD-2-Clause), see note 3 |
| `lib/libvmmapi/machine/vmm_dev.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | no tag and no header; covered by the dhyve-src LICENSE (BSD-2-Clause), see note 3 |
| `lib/libvmmapi/vmmapi.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `lib/libvmmapi/vmmapi.h` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/amd64/include/vmm.h` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/amd64/include/vmm_dev.h` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/amd64/vmm/dhyve_klog.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/dhyve_klog.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/intel/ept.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/intel/ept.h` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/intel/vmx.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us, and with our own changes | BSD-2-Clause |
| `sys/amd64/vmm/intel/vmx.h` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us, and with our own changes | BSD-2-Clause |
| `sys/amd64/vmm/intel/vmx_controls.h` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/intel/vmx_det.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/intel/vmx_det.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/intel/vmx_msr.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/amd64/vmm/io/vatpic.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/io/vatpit.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | no SPDX tag; BSD 2-clause text in the file header |
| `sys/amd64/vmm/io/vatpit.h` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/io/vhpet.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/amd64/vmm/io/vhpet.h` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/io/vioapic.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/amd64/vmm/io/vlapic.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us, and with our own changes | BSD-2-Clause |
| `sys/amd64/vmm/io/vlapic.h` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/io/vlapic_priv.h` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/amd64/vmm/io/vpmtmr.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/io/vpmtmr.h` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/io/vrtc.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/io/vrtc.h` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `sys/amd64/vmm/vmm.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/amd64/vmm/vmm_dev_machdep.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/amd64/vmm/x86.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/amd64/vmm/x86.h` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/dev/vmm/vmm_dev.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/dev/vmm/vmm_mem.h` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `sys/modules/vmm/Makefile` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | no tag and no header; a FreeBSD makefile, see note 4 |
| `sys/x86/include/specialreg.h` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-3-Clause |
| `usr.sbin/bhyve/Makefile` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | no tag and no header; a FreeBSD makefile, see note 4 |
| `usr.sbin/bhyve/amd64/bhyverun_machdep.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `usr.sbin/bhyve/amd64/rtc.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/amd64/vmexit.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/amd64/xmsr.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/bhyverun.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `usr.sbin/bhyve/bhyverun.h` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/bootrom.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/bootrom.h` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/det_rand.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/det_rand.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/det_state.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/det_state.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/det_timer.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/det_timer.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/dhyve_klog_drain.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/dhyve_klog_drain.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/dhyve_log.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/dhyve_log.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/director_runtime.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/director_runtime.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/gdb.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/linux_loader.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/linux_loader.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/pci_emul.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `usr.sbin/bhyve/pci_virtio_rnd.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/pmem_image.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/pmem_image.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/snapshot.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us | BSD-2-Clause |
| `usr.sbin/bhyve/uart_backend.c` | modified | FreeBSD file with dhyve changes, merged with 15.2 by us, and with our own changes | BSD-2-Clause |
| `usr.sbin/bhyve/uart_backend.h` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/uart_backend_det.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/uart_backend_det.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/uart_emul.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/vmcall.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/vmcall.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/vmgenc.c` | modified | FreeBSD file with dhyve changes (same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/vtime.c` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |
| `usr.sbin/bhyve/vtime.h` | added | dhyve (added by dhyve; same bytes as dhyve-src) | BSD-2-Clause |

Totals: 29 added, 50 modified; 72 files carry `BSD-2-Clause`, 1 carries `BSD-3-Clause`, 1 has BSD 2-clause text without a
tag, and 5 have no tag at all.

## Notices of the FreeBSD files

Made by `dhyve-make-notices.sh` from the pinned release source; do not edit between the marker lines. Regenerate with
`dhyve-make-notices.sh PIN TREE`, and check with `dhyve-make-notices.sh --check THIRD-PARTY.md PIN TREE`.

<!-- BEGIN generated by dhyve-make-notices.sh: do not edit by hand -->

### FreeBSD files modified by the patch

The patch changes 50 files of the FreeBSD 15.2-RELEASE source. It shows only some of their lines, so their notices are
reproduced here, as the BSD licences require. The pinned source (`dhyve.pin`) is the source of this section: every file was
checked against its pinned hash before its header was read. The copyright lines are copied as the files have them. Which
holder a file names is for a person to confirm; nothing here has been edited.

#### Licence texts

**Licence text 1** (4 files)

    Redistribution and use in source and binary forms, with or without
    modification, are permitted provided that the following conditions
    are met:
    1. Redistributions of source code must retain the above copyright
    notice unmodified, this list of conditions, and the following
    disclaimer.
    2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.
    THIS SOFTWARE IS PROVIDED BY THE AUTHOR ``AS IS'' AND ANY EXPRESS OR
    IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES
    OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
    IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY DIRECT, INDIRECT,
    INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
    NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
    DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
    THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
    (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
    THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

Carried by: `sys/amd64/vmm/io/vpmtmr.c`, `sys/amd64/vmm/io/vpmtmr.h`, `sys/amd64/vmm/io/vrtc.c`, `sys/amd64/vmm/io/vrtc.h`

**Licence text 2** (2 files)

    Redistribution and use in source and binary forms, with or without
    modification, are permitted provided that the following conditions
    are met:
    1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
    2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.
    THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
    ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
    IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
    ARE DISCLAIMED.  IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE
    FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
    DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
    OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
    HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
    LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
    OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
    SUCH DAMAGE.

Carried by: `usr.sbin/bhyve/gdb.c`, `usr.sbin/bhyve/vmgenc.c`

**Licence text 3** (1 files)

    Redistribution and use in source and binary forms, with or without
    modification, are permitted provided that the following conditions
    are met:
    1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer
    in this position and unchanged.
    2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.
    THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
    ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
    IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
    ARE DISCLAIMED.  IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE
    FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
    DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
    OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
    HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
    LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
    OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
    SUCH DAMAGE.

Carried by: `usr.sbin/bhyve/pci_virtio_rnd.c`

**Licence text 4** (3 files)

    Redistribution and use in source and binary forms, with or without
    modification, are permitted provided that the following conditions
    are met:
    1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
    2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.
    THIS SOFTWARE IS PROVIDED BY THE AUTHOR ``AS IS'' AND
    ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
    IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
    ARE DISCLAIMED.  IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE
    FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
    DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
    OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
    HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
    LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
    OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
    SUCH DAMAGE.

Carried by: `sys/amd64/vmm/io/vatpic.c`, `usr.sbin/bhyve/bootrom.c`, `usr.sbin/bhyve/bootrom.h`

**Licence text 5** (1 files)

    Redistribution and use in source and binary forms, with or without
    modification, are permitted provided that the following conditions
    are met:
    1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
    2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.
    3. Neither the name of the University nor the names of its contributors
    may be used to endorse or promote products derived from this software
    without specific prior written permission.
    THIS SOFTWARE IS PROVIDED BY THE REGENTS AND CONTRIBUTORS ``AS IS'' AND
    ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
    IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
    ARE DISCLAIMED.  IN NO EVENT SHALL THE REGENTS OR CONTRIBUTORS BE LIABLE
    FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
    DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
    OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
    HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
    LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
    OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
    SUCH DAMAGE.

Carried by: `sys/x86/include/specialreg.h`

**Licence text 6** (34 files)

    Redistribution and use in source and binary forms, with or without
    modification, are permitted provided that the following conditions
    are met:
    1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
    2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.
    THIS SOFTWARE IS PROVIDED BY NETAPP, INC ``AS IS'' AND
    ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
    IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
    ARE DISCLAIMED.  IN NO EVENT SHALL NETAPP, INC OR CONTRIBUTORS BE LIABLE
    FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
    DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
    OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
    HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
    LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
    OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
    SUCH DAMAGE.

Carried by: `lib/libvmmapi/amd64/vmmapi_machdep.c`, `lib/libvmmapi/vmmapi.c`, `lib/libvmmapi/vmmapi.h`, `sys/amd64/include/vmm.h`, `sys/amd64/include/vmm_dev.h`, `sys/amd64/vmm/intel/ept.c`, `sys/amd64/vmm/intel/ept.h`, `sys/amd64/vmm/intel/vmx.c`, `sys/amd64/vmm/intel/vmx.h`, `sys/amd64/vmm/intel/vmx_controls.h`, `sys/amd64/vmm/intel/vmx_msr.c`, `sys/amd64/vmm/io/vatpit.c`, `sys/amd64/vmm/io/vatpit.h`, `sys/amd64/vmm/io/vhpet.c`, `sys/amd64/vmm/io/vhpet.h`, `sys/amd64/vmm/io/vioapic.c`, `sys/amd64/vmm/io/vlapic.c`, `sys/amd64/vmm/io/vlapic.h`, `sys/amd64/vmm/io/vlapic_priv.h`, `sys/amd64/vmm/vmm.c`, `sys/amd64/vmm/vmm_dev_machdep.c`, `sys/amd64/vmm/x86.c`, `sys/amd64/vmm/x86.h`, `usr.sbin/bhyve/amd64/bhyverun_machdep.c`, `usr.sbin/bhyve/amd64/rtc.c`, `usr.sbin/bhyve/amd64/vmexit.c`, `usr.sbin/bhyve/amd64/xmsr.c`, `usr.sbin/bhyve/bhyverun.c`, `usr.sbin/bhyve/bhyverun.h`, `usr.sbin/bhyve/pci_emul.c`, `usr.sbin/bhyve/snapshot.c`, `usr.sbin/bhyve/uart_backend.c`, `usr.sbin/bhyve/uart_backend.h`, `usr.sbin/bhyve/uart_emul.c`

#### SPDX tags in those files

- `BSD-2-Clause`: `lib/libvmmapi/amd64/vmmapi_machdep.c`, `lib/libvmmapi/vmmapi.c`, `lib/libvmmapi/vmmapi.h`, `sys/amd64/include/vmm.h`, `sys/amd64/include/vmm_dev.h`, `sys/amd64/vmm/intel/ept.c`, `sys/amd64/vmm/intel/ept.h`, `sys/amd64/vmm/intel/vmx.c`, `sys/amd64/vmm/intel/vmx.h`, `sys/amd64/vmm/intel/vmx_controls.h`, `sys/amd64/vmm/intel/vmx_msr.c`, `sys/amd64/vmm/io/vatpic.c`, `sys/amd64/vmm/io/vatpit.h`, `sys/amd64/vmm/io/vhpet.c`, `sys/amd64/vmm/io/vhpet.h`, `sys/amd64/vmm/io/vioapic.c`, `sys/amd64/vmm/io/vlapic.c`, `sys/amd64/vmm/io/vlapic.h`, `sys/amd64/vmm/io/vlapic_priv.h`, `sys/amd64/vmm/io/vpmtmr.c`, `sys/amd64/vmm/io/vpmtmr.h`, `sys/amd64/vmm/io/vrtc.c`, `sys/amd64/vmm/io/vrtc.h`, `sys/amd64/vmm/vmm.c`, `sys/amd64/vmm/vmm_dev_machdep.c`, `sys/amd64/vmm/x86.c`, `sys/amd64/vmm/x86.h`, `sys/dev/vmm/vmm_dev.c`, `sys/dev/vmm/vmm_mem.h`, `usr.sbin/bhyve/amd64/bhyverun_machdep.c`, `usr.sbin/bhyve/amd64/rtc.c`, `usr.sbin/bhyve/amd64/vmexit.c`, `usr.sbin/bhyve/amd64/xmsr.c`, `usr.sbin/bhyve/bhyverun.c`, `usr.sbin/bhyve/bhyverun.h`, `usr.sbin/bhyve/bootrom.c`, `usr.sbin/bhyve/bootrom.h`, `usr.sbin/bhyve/gdb.c`, `usr.sbin/bhyve/pci_emul.c`, `usr.sbin/bhyve/pci_virtio_rnd.c`, `usr.sbin/bhyve/snapshot.c`, `usr.sbin/bhyve/uart_backend.c`, `usr.sbin/bhyve/uart_backend.h`, `usr.sbin/bhyve/uart_emul.c`, `usr.sbin/bhyve/vmgenc.c`
- `BSD-3-Clause`: `sys/x86/include/specialreg.h`

#### Copyright and attribution lines, and the files that name them

- `All rights reserved.`: `lib/libvmmapi/amd64/vmmapi_machdep.c`, `lib/libvmmapi/vmmapi.c`, `lib/libvmmapi/vmmapi.h`, `sys/amd64/include/vmm.h`, `sys/amd64/include/vmm_dev.h`, `sys/amd64/vmm/intel/ept.c`, `sys/amd64/vmm/intel/ept.h`, `sys/amd64/vmm/intel/vmx.c`, `sys/amd64/vmm/intel/vmx.h`, `sys/amd64/vmm/intel/vmx_controls.h`, `sys/amd64/vmm/intel/vmx_msr.c`, `sys/amd64/vmm/io/vatpic.c`, `sys/amd64/vmm/io/vatpit.c`, `sys/amd64/vmm/io/vatpit.h`, `sys/amd64/vmm/io/vhpet.c`, `sys/amd64/vmm/io/vhpet.h`, `sys/amd64/vmm/io/vioapic.c`, `sys/amd64/vmm/io/vlapic.c`, `sys/amd64/vmm/io/vlapic.h`, `sys/amd64/vmm/io/vlapic_priv.h`, `sys/amd64/vmm/io/vpmtmr.c`, `sys/amd64/vmm/io/vpmtmr.h`, `sys/amd64/vmm/io/vrtc.c`, `sys/amd64/vmm/io/vrtc.h`, `sys/amd64/vmm/vmm.c`, `sys/amd64/vmm/vmm_dev_machdep.c`, `sys/amd64/vmm/x86.c`, `sys/amd64/vmm/x86.h`, `sys/dev/vmm/vmm_dev.c`, `sys/dev/vmm/vmm_mem.h`, `sys/x86/include/specialreg.h`, `usr.sbin/bhyve/amd64/bhyverun_machdep.c`, `usr.sbin/bhyve/amd64/rtc.c`, `usr.sbin/bhyve/amd64/vmexit.c`, `usr.sbin/bhyve/amd64/xmsr.c`, `usr.sbin/bhyve/bhyverun.c`, `usr.sbin/bhyve/bhyverun.h`, `usr.sbin/bhyve/bootrom.c`, `usr.sbin/bhyve/bootrom.h`, `usr.sbin/bhyve/pci_emul.c`, `usr.sbin/bhyve/pci_virtio_rnd.c`, `usr.sbin/bhyve/snapshot.c`, `usr.sbin/bhyve/uart_backend.c`, `usr.sbin/bhyve/uart_backend.h`, `usr.sbin/bhyve/uart_emul.c`
- `Copyright (C) 2015 Mihai Carabas <mihai.carabas@gmail.com>`: `sys/dev/vmm/vmm_dev.c`
- `Copyright (c) 1991 The Regents of the University of California.`: `sys/x86/include/specialreg.h`
- `Copyright (c) 2011 NetApp, Inc.`: `lib/libvmmapi/amd64/vmmapi_machdep.c`, `lib/libvmmapi/vmmapi.c`, `lib/libvmmapi/vmmapi.h`, `sys/amd64/include/vmm.h`, `sys/amd64/include/vmm_dev.h`, `sys/amd64/vmm/intel/ept.c`, `sys/amd64/vmm/intel/ept.h`, `sys/amd64/vmm/intel/vmx.c`, `sys/amd64/vmm/intel/vmx.h`, `sys/amd64/vmm/intel/vmx_controls.h`, `sys/amd64/vmm/intel/vmx_msr.c`, `sys/amd64/vmm/io/vatpit.c`, `sys/amd64/vmm/io/vatpit.h`, `sys/amd64/vmm/io/vlapic.c`, `sys/amd64/vmm/io/vlapic.h`, `sys/amd64/vmm/vmm.c`, `sys/amd64/vmm/vmm_dev_machdep.c`, `sys/amd64/vmm/x86.c`, `sys/amd64/vmm/x86.h`, `sys/dev/vmm/vmm_dev.c`, `sys/dev/vmm/vmm_mem.h`, `usr.sbin/bhyve/amd64/bhyverun_machdep.c`, `usr.sbin/bhyve/amd64/rtc.c`, `usr.sbin/bhyve/amd64/vmexit.c`, `usr.sbin/bhyve/amd64/xmsr.c`, `usr.sbin/bhyve/bhyverun.c`, `usr.sbin/bhyve/bhyverun.h`, `usr.sbin/bhyve/pci_emul.c`
- `Copyright (c) 2012 NetApp, Inc.`: `usr.sbin/bhyve/uart_backend.c`, `usr.sbin/bhyve/uart_backend.h`, `usr.sbin/bhyve/uart_emul.c`
- `Copyright (c) 2013 Neel Natu <neel@freebsd.org>`: `sys/amd64/vmm/io/vhpet.c`, `sys/amd64/vmm/io/vhpet.h`, `sys/amd64/vmm/io/vioapic.c`, `sys/amd64/vmm/io/vlapic_priv.h`, `usr.sbin/bhyve/uart_backend.c`, `usr.sbin/bhyve/uart_backend.h`, `usr.sbin/bhyve/uart_emul.c`
- `Copyright (c) 2013 Tycho Nightingale <tycho.nightingale@pluribusnetworks.com>`: `sys/amd64/vmm/io/vhpet.c`, `sys/amd64/vmm/io/vhpet.h`, `sys/amd64/vmm/io/vioapic.c`
- `Copyright (c) 2014 Nahanni Systems Inc.`: `usr.sbin/bhyve/pci_virtio_rnd.c`
- `Copyright (c) 2014 Neel Natu (neel@freebsd.org)`: `sys/amd64/vmm/io/vpmtmr.h`, `sys/amd64/vmm/io/vrtc.h`
- `Copyright (c) 2014 Tycho Nightingale <tycho.nightingale@pluribusnetworks.com>`: `sys/amd64/vmm/io/vatpic.c`, `sys/amd64/vmm/io/vatpit.c`, `sys/amd64/vmm/io/vatpit.h`
- `Copyright (c) 2014, Neel Natu (neel@freebsd.org)`: `sys/amd64/vmm/io/vpmtmr.c`, `sys/amd64/vmm/io/vrtc.c`
- `Copyright (c) 2015 Neel Natu <neel@freebsd.org>`: `usr.sbin/bhyve/bootrom.c`, `usr.sbin/bhyve/bootrom.h`
- `Copyright (c) 2016 Flavius Anton`: `usr.sbin/bhyve/snapshot.c`
- `Copyright (c) 2016 Mihai Tiganus`: `usr.sbin/bhyve/snapshot.c`
- `Copyright (c) 2016-2019 Mihai Carabas`: `usr.sbin/bhyve/snapshot.c`
- `Copyright (c) 2017-2018 John H. Baldwin <jhb@FreeBSD.org>`: `usr.sbin/bhyve/gdb.c`
- `Copyright (c) 2017-2019 Darius Mihai`: `usr.sbin/bhyve/snapshot.c`
- `Copyright (c) 2017-2019 Elena Mihailescu`: `usr.sbin/bhyve/snapshot.c`
- `Copyright (c) 2018 Joyent, Inc.`: `sys/amd64/vmm/intel/vmx.c`, `sys/amd64/vmm/io/vatpit.c`
- `Copyright (c) 2018-2019 Sergiu Weisz`: `usr.sbin/bhyve/snapshot.c`
- `Copyright (c) 2019 Joyent, Inc.`: `sys/amd64/vmm/io/vlapic.c`
- `Copyright 2020 Conrad Meyer <cem@FreeBSD.org>.  All rights reserved.`: `usr.sbin/bhyve/vmgenc.c`
- `The bhyve-snapshot feature was developed under sponsorships`: `usr.sbin/bhyve/snapshot.c`
- `from Matthew Grooms.`: `usr.sbin/bhyve/snapshot.c`

#### Files without a licence text in their header

- `lib/libvmmapi/Makefile`: no header, no SPDX tag
- `sys/dev/vmm/vmm_dev.c`: SPDX tag `BSD-2-Clause`, no licence text
- `sys/dev/vmm/vmm_mem.h`: SPDX tag `BSD-2-Clause`, no licence text
- `sys/modules/vmm/Makefile`: no header, no SPDX tag
- `usr.sbin/bhyve/Makefile`: no header, no SPDX tag

A file with an SPDX tag and no text is under the licence the tag names. Nothing was added to any file.

<!-- END generated by dhyve-make-notices.sh -->

## Files whose licence is not plainly BSD-2-Clause

Nothing in the patch is under a licence other than a BSD one. The exceptions to "BSD-2-Clause, tagged in the file" are these:

| File | What it is |
| --- | --- |
| `sys/x86/include/specialreg.h` | **BSD-3-Clause** (FreeBSD's own header, tagged so). The only file in the patch under that licence. |
| `sys/amd64/vmm/io/vatpit.c` | No SPDX tag; the file header holds the BSD 2-clause text (FreeBSD's own file). |
| `lib/libvmmapi/Makefile`, `sys/modules/vmm/Makefile`, `usr.sbin/bhyve/Makefile` | FreeBSD makefiles with no tag and no header; see note 4. |
| `lib/libvmmapi/machine/vmm.h`, `lib/libvmmapi/machine/vmm_dev.h` | Added by dhyve; one `#include` line each, no header; covered by the dhyve-src `LICENSE` (see note 3). |

Every other file in the table above is tagged `BSD-2-Clause` in its header. FreeBSD files keep the notices they have; the
copyright lines and licence texts of the files the patch modifies are reproduced in the next section.

## Notes

1. **Nothing in the patch is under a licence other than BSD.** We searched the added lines for GPL, GNU, Apache, MIT, zlib,
   public-domain and "copied from" wording and found none.
2. **`usr.sbin/bhyve/linux_loader.c` and `linux_loader.h`** load a Linux kernel image by the Linux x86 boot protocol. Their
   headers say BSD-2-Clause, dhyve contributors, and refer to `Documentation/arch/x86/boot.rst` in the Linux kernel source.
   The structure layout and constants follow that documented interface. We compared the two files with Linux's
   `asm/bootparam.h` and `asm/e820.h`: no lines are copied beyond closing brackets. The dhyve authors have not been asked.
3. **`lib/libvmmapi/machine/vmm.h` and `vmm_dev.h`** each hold one `#include` line and no header. They are added by dhyve (same
   bytes as dhyve-src), whose repository `LICENSE` covers them.
4. **Makefiles** (`lib/libvmmapi/Makefile`, `sys/modules/vmm/Makefile`, `usr.sbin/bhyve/Makefile`) are FreeBSD files that carry
   no tag and no header. The FreeBSD source tree has its own `COPYRIGHT` file (`usr/src/COPYRIGHT` in `src.txz`): it says that the
   compilation of software known as FreeBSD, Copyright (c) 1992-2025 The FreeBSD Project, is distributed under a BSD 2-clause
   licence, and that 4.4BSD and 4.4BSD-Lite software is distributed under the University of California terms it sets out. We
   cite that file for these three Makefiles; whether it covers a given file is for a person to confirm. They are modified, not new.
5. The dhyve repository also holds files that are **not** in the patch (its own `README.md`, a script and some tools). The
   patch maker leaves them out by the list in `patch-exclude.txt`.
