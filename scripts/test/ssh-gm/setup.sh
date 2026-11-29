#!/bin/sh
set -eu
umask 077
mkdir -p /lab /run/sshd
id fixture >/dev/null 2>&1 || useradd -m -s /bin/sh fixture
ssh-keygen -q -t ed25519 -N '' -f /lab/host_ed25519
ssh-keygen -q -t sm2 -N '' -f /lab/host_sm2
ssh-keygen -q -t sm2 -N '' -f /lab/client_sm2
# The encryption passphrase is the disposable fixture password, supplied by askpass.
cp /lab/client_sm2 /lab/client_sm2_encrypted
SSH_ASKPASS=/lab/askpass SSH_ASKPASS_REQUIRE=force DISPLAY=fixture \
    ssh-keygen -p -P '' -f /lab/client_sm2_encrypted < /dev/null
install -d -m 700 -o fixture -g fixture /home/fixture/.ssh
install -m 600 -o fixture -g fixture /lab/client_sm2.pub /home/fixture/.ssh/authorized_keys
awk '{print "gm-fixture " $1 " " $2}' /lab/host_sm2.pub > /lab/known_hosts
cat > /lab/sshd-standard.conf <<'EOF'
Port 2222
ListenAddress 0.0.0.0
HostKey /lab/host_ed25519
PidFile /lab/sshd-standard.pid
PasswordAuthentication yes
KbdInteractiveAuthentication no
UsePAM no
PermitRootLogin no
AllowUsers fixture
Subsystem sftp internal-sftp
LogLevel VERBOSE
EOF
cat > /lab/sshd-gm.conf <<'EOF'
Port 2223
ListenAddress 0.0.0.0
HostKey /lab/host_sm2
PidFile /lab/sshd-gm.pid
KexAlgorithms sm2-sm3
HostKeyAlgorithms sm2
Ciphers sm4-ctr
MACs hmac-sm3
PubkeyAcceptedAlgorithms sm2
PasswordAuthentication yes
KbdInteractiveAuthentication no
UsePAM no
PermitRootLogin no
AllowUsers fixture
Subsystem sftp internal-sftp
LogLevel VERBOSE
EOF
cat > /lab/askpass <<'EOF'
#!/bin/sh
cat /lab/password
EOF
chmod 700 /lab/askpass
/usr/sbin/sshd -t -f /lab/sshd-standard.conf
/usr/sbin/sshd -t -f /lab/sshd-gm.conf
/usr/sbin/sshd -f /lab/sshd-standard.conf -E /lab/sshd-standard.log
/usr/sbin/sshd -f /lab/sshd-gm.conf -E /lab/sshd-gm.log
