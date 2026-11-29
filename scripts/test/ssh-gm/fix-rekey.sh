#!/bin/sh
# Only for the disposable test container; never replaces the packaged sshd.
set -eu
cd /lab
dnf --disablerepo='*' --enablerepo=OS --enablerepo=update install -y \
    gcc make rpm-build openssl-devel zlib-devel patch curl autoconf automake libtool
curl -fL --retry 3 -o openssh.src.rpm \
    https://repo.openeuler.org/openEuler-24.03-LTS/update/source/Packages/openssh-9.3p2-11.oe2403.src.rpm
printf '%s  %s\n' 1a92f9576e291e27a1ab1b81d755fd356bfd22d0e2a5466bd01bb5d31a5a1fba openssh.src.rpm | sha256sum -c -
rpm -i openssh.src.rpm
rpmbuild -bp --nodeps /root/rpmbuild/SPECS/openssh.spec
cd /root/rpmbuild/BUILD/openssh-9.3p2
python3 - <<'PYTHON'
from pathlib import Path
path = Path('monitor.c')
source = path.read_text()
needle = '\tkex->kex[KEX_ECDH_SHA2] = kex_gen_server;'
assert source.count(needle) == 1
source = source.replace(needle, needle + '\n\tkex->kex[KEX_SM2_SM3] = kex_gen_server;')
path.write_text(source)
PYTHON
./configure --prefix=/opt/gm-fixed --sysconfdir=/lab/fixed \
    --with-privsep-path=/var/empty/sshd --without-pam
make -j4 ssh sshd ssh-keygen sftp
cc -w -I. /lab/kap_reference.c kexsm2.c -lcrypto -o /lab/kap_reference
/lab/kap_reference
