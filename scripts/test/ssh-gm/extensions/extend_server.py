"""Experimental peer only: expose OpenSSL's SM4-CBC through SSH framing."""
from pathlib import Path
p = Path('/root/rpmbuild/BUILD/openssh-9.3p2/cipher.c')
s = p.read_text()
needle = '{ "sm4-ctr",            16, 16, 0, 0, 0, EVP_sm4_ctr },'
assert s.count(needle) == 1
s = s.replace(needle, needle + '\n\t{ "sm4-cbc", 16, 16, 0, 0, CFLAG_CBC, EVP_sm4_cbc },')
p.write_text(s)
