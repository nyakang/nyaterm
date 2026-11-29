#!/usr/bin/env python3
"""Validate product-pinned SM4-CBC and PKCS#8 imports against an OpenSSL peer."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib
import uuid
from prepare import prepare

HERE = Path(__file__).resolve().parent
FIXTURE = HERE.parent
ROOT = HERE.parents[3]
IMAGE = 'openeuler/openeuler:24.03-lts@sha256:ace677f48c79ae6bc17046cb8c2940b38f7050afc752c8463e1553b9e7b60974'


def run(args, *, data=None, env=None, cwd=None, timeout=900):
    result = subprocess.run(args, input=data, env=env, cwd=cwd, capture_output=True, timeout=timeout)
    if result.returncode:
        raise RuntimeError(f'{args[0]} failed ({result.returncode}):\n' + result.stdout.decode(errors='replace')[-5000:] + result.stderr.decode(errors='replace')[-5000:])
    return result.stdout + result.stderr


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--offline', action='store_true', help='check stored imports and public-key copying without Docker')
    parser.add_argument('--output', type=Path, default=ROOT/'target/ssh-gm-extensions')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    # A failed rerun must not leave an earlier success report in place.
    (output/'report.json').unlink(missing_ok=True)
    container = 'nyaterm-gm-extensions-' + uuid.uuid4().hex[:8]
    created = False
    def revision():
        return tomllib.loads((ROOT/'Cargo.toml').read_text())['workspace']['dependencies']['russh']['rev']
    pinned_revision = revision()
    with tempfile.TemporaryDirectory(prefix='nyaterm-gm-extensions-') as temporary:
        root = Path(temporary)
        keys = root/'keys'
        prepare(keys)
        environment = os.environ.copy()
        environment['GM_EXT_FIXTURES'] = str(keys)
        def cargo(package, target, test, log):
            assert revision() == pinned_revision, "production dependency changed during validation"
            result = run(['cargo','test','--locked','-p',package,'--test',target,test,'--','--ignored','--test-threads=1'],env=environment,cwd=ROOT,timeout=1800)
            (output/log).write_bytes(result)
        try:
            print('Checking stored imports and public-key copying with production dependencies',flush=True)
            cargo('nyaterm-store','ssh_pkcs8_import','import_pkcs8','import.log')
            cargo('nyaterm-transport','ssh_gm_extensions','pkcs8_copy','formats.log')
            if args.offline:
                report = {'russh_revision':pinned_revision, 'offline_only':True, 'stored_pkcs8_import_and_copy':'passed'}
                (output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
                print(json.dumps(report,indent=2),flush=True)
                return
            print('Preparing a loopback-only experimental OpenSSH peer',flush=True)
            run(['docker','run','-d','--name',container,'--label','nyaterm.test=gm-extensions','-p','127.0.0.1::2223',IMAGE,'sleep','infinity'])
            created = True
            def dex(command, **kwargs): return run(['docker','exec','-i',container,*command], **kwargs)
            (output/'install.log').write_bytes(dex(['dnf','--disablerepo=*','--enablerepo=OS','--enablerepo=update','install','-y','openssh-server-9.3p2-11.oe2403','openssh-clients-9.3p2-11.oe2403','openssl','python3','shadow-utils']))
            run(['docker','cp',str(FIXTURE)+'/.',container+':/lab'])
            run(['docker','cp',str(keys/'password'),container+':/lab/password'])
            dex(['sh','-c',"printf '#!/bin/sh\ncat /lab/password\n' > /lab/askpass; chmod 700 /lab/askpass"])
            dex(['sh','/lab/setup.sh'])
            dex(['chpasswd'],data=b'fixture:'+ (keys/'password').read_bytes()+b'\n')
            (output/'server-build.log').write_bytes(dex(['sh','/lab/fix-rekey.sh'],timeout=1200))
            dex(['python3','/lab/extensions/extend_server.py'])
            (output/'server-cbc-build.log').write_bytes(dex(['make','-C','/root/rpmbuild/BUILD/openssh-9.3p2','-j4','ssh','sshd'],timeout=600))
            run(['docker','cp',str(keys/'client.pub'),container+':/lab/pkcs8-client.pub'])
            dex(['sh','-c','cat /lab/pkcs8-client.pub >> /home/fixture/.ssh/authorized_keys'])
            dex(['sh','-c',"kill $(cat /lab/sshd-gm.pid); sed -e 's/sm4-ctr/sm4-cbc/' -e 's/LogLevel VERBOSE/LogLevel DEBUG1/' /lab/sshd-gm.conf > /lab/sshd-cbc.conf; printf '\nRekeyLimit 16K\n' >> /lab/sshd-cbc.conf"])
            dex(['/root/rpmbuild/BUILD/openssh-9.3p2/sshd','-f','/lab/sshd-cbc.conf','-E','/lab/sshd-cbc.log'])
            # Verify the modified OpenSSL-based client against its server first.
            reference = dex(['/root/rpmbuild/BUILD/openssh-9.3p2/ssh','-F','/dev/null','-p','2223','-o','HostKeyAlias=gm-fixture','-o','UserKnownHostsFile=/lab/known_hosts','-o','StrictHostKeyChecking=yes','-o','KexAlgorithms=sm2-sm3','-o','HostKeyAlgorithms=sm2','-o','Ciphers=sm4-cbc','-o','MACs=hmac-sm3','-o','PubkeyAcceptedAlgorithms=sm2','-o','BatchMode=yes','-i','/lab/client_sm2','fixture@127.0.0.1','printf cbc-reference-ok'])
            assert reference == b'cbc-reference-ok'
            (keys/'host.pub').write_bytes(dex(['cat','/lab/host_sm2.pub']))
            inspection = json.loads(run(['docker','inspect',container]))[0]
            binding = inspection['NetworkSettings']['Ports']['2223/tcp']
            assert len(binding)==1 and binding[0]['HostIp']=='127.0.0.1'
            environment['GM_EXT_PORT'] = binding[0]['HostPort']
            print('Running CBC + PKCS#8 authentication, bulk traffic and rekey',flush=True)
            cargo('nyaterm-transport','ssh_gm_extensions','sm4_cbc','live.log')
            host = (keys/'host.pub').read_text().split()[1]
            environment.update({
                'NYATERM_GM_PORT':environment['GM_EXT_PORT'], 'NYATERM_GM_HOST_KEY':host,
                'NYATERM_GM_PASSWORD':(keys/'password').read_text(), 'NYATERM_GM_CIPHER':'sm4-cbc',
                'NYATERM_TEST_SFTP_HOST':'127.0.0.1', 'NYATERM_TEST_SFTP_PORT':environment['GM_EXT_PORT'],
                'NYATERM_TEST_SFTP_USERNAME':'fixture', 'NYATERM_TEST_SFTP_PASSWORD':(keys/'password').read_text(),
                'NYATERM_TEST_SFTP_KEY':host, 'NYATERM_TEST_SFTP_GM':'1', 'NYATERM_TEST_SFTP_GM_CIPHER':'sm4-cbc',
                'NYATERM_TEST_SFTP_ROOT':'/home/fixture',
                'NYATERM_TEST_SFTP_PRIVATE_KEY_FILE':str(keys/'imported/aes256-sha256.der'),
                'NYATERM_TEST_SFTP_KEY_PASSWORD_FILE':str(keys/'password'),
            })
            cargo('nyaterm-transport','ssh_gm_live','gm_terminal_and_exec','terminal.log')
            cargo('nyaterm-files','sftp_service_e2e','sftp_service_round_trips_file_manager_operations','sftp.log')
            log = dex(['cat','/lab/sshd-cbc.log'])
            (output/'server.log').write_bytes(log)
            report = {'russh_revision':pinned_revision,'production_dependencies':True,'experimental_peer':True,'reference_sm4_cbc':'passed','pkcs8_and_cbc_live':'passed','server_newkeys_received':log.count(b'SSH2_MSG_NEWKEYS received'),'not_supported':['PBES2 SM4-CBC encryption of PKCS#8','PBKDF2-HMAC-SHA1 PKCS#8 without additional features','SM2 certificates'],'not_verified':['unmodified vendor SM4-CBC sshd','Windows/macOS']}
            assert report['server_newkeys_received'] > 10
            (output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
            print(json.dumps(report,indent=2),flush=True)
        finally:
            if created: run(['docker','rm','-f',container])

if __name__ == '__main__': main()
