"""Create independent OpenSSL fixture keys; never print private material."""
import os
from pathlib import Path
import secrets
import subprocess


def prepare(root: Path):
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    password = secrets.token_urlsafe(32)
    (root / 'password').write_text(password)
    os.chmod(root / 'password', 0o600)

    def openssl(*args):
        subprocess.run(['openssl', *args], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)

    openssl('genpkey', '-algorithm', 'SM2', '-out', str(root / 'plain.pem'))
    openssl('pkcs8', '-topk8', '-nocrypt', '-in', str(root / 'plain.pem'),
            '-outform', 'DER', '-out', str(root / 'plain.der'))
    for name, options in [
        ('aes256-sha256', ['-v2', 'aes-256-cbc', '-v2prf', 'hmacWithSHA256']),
        ('aes128-sha256', ['-v2', 'aes-128-cbc', '-v2prf', 'hmacWithSHA256']),
        ('aes256-sha1', ['-v2', 'aes-256-cbc', '-v2prf', 'hmacWithSHA1']),
        ('scrypt-aes256', ['-scrypt', '-v2', 'aes-256-cbc']),
        ('sm4-sha256', ['-v2', 'sm4-cbc', '-v2prf', 'hmacWithSHA256']),
    ]:
        for format in ['PEM', 'DER']:
            openssl('pkcs8', '-topk8', '-in', str(root / 'plain.pem'),
                    '-passout', 'file:' + str(root / 'password'), *options,
                    '-outform', format, '-out', str(root / (name + '.' + format.lower())))
    for path in root.iterdir():
        path.chmod(0o600)
