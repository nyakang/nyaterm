#!/usr/bin/env python3
"""Exercise a real openEuler GM SSH peer and NyaTerm's explicit GM profile."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import subprocess
import uuid

ROOT = Path(__file__).resolve().parents[3]
FIXTURE = Path(__file__).resolve().parent
IMAGE = "openeuler/openeuler:24.03-lts@sha256:ace677f48c79ae6bc17046cb8c2940b38f7050afc752c8463e1553b9e7b60974"


def run(args, *, data=None, env=None, timeout=120, check=True):
    result = subprocess.run(
        args, input=data, capture_output=True, env=env, cwd=ROOT, timeout=timeout
    )
    if check and result.returncode:
        raise RuntimeError(
            f"{args[0]} failed ({result.returncode}):\n"
            + result.stdout.decode(errors="replace")[-6000:]
            + result.stderr.decode(errors="replace")[-6000:]
        )
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "target/ssh-gm-validation")
    parser.add_argument("--cargo-config", type=Path, help="optional development Cargo overrides")
    parser.add_argument("--container", help="reuse an already prepared issue-1387 fixture")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    container = args.container or f"nyaterm-gm-1387-{uuid.uuid4().hex[:8]}"
    created = False

    def docker_exec(command, **kwargs):
        return run(["docker", "exec", "-i", container, *command], **kwargs)

    def cargo(command, environment, name):
        print(f"Running {name}", flush=True)
        config = ["--config", str(args.cargo_config)] if args.cargo_config else []
        result = run(["cargo", *config, *command], env=environment, timeout=1800)
        (output / f"{name}.log").write_bytes(result.stdout + result.stderr)
        return "passed"

    try:
        if not args.container:
            run([
                "docker", "run", "-d", "--name", container,
                "--label", "nyaterm.test=issue-1387",
                "-p", "127.0.0.1::2222", "-p", "127.0.0.1::2223",
                IMAGE, "sleep", "infinity",
            ], timeout=300)
            created = True
            print("Installing openEuler OpenSSH fixture packages", flush=True)
            result = docker_exec([
                "dnf", "--disablerepo=*", "--enablerepo=OS", "--enablerepo=update",
                "install", "-y", "openssh-server-9.3p2-11.oe2403",
                "openssh-clients-9.3p2-11.oe2403", "openssl", "python3", "shadow-utils",
            ], timeout=900)
            (output / "install.log").write_bytes(result.stdout + result.stderr)
            run(["docker", "cp", str(FIXTURE) + "/.", container + ":/lab"])
            password = secrets.token_urlsafe(32)
            docker_exec(["sh", "-c", "umask 077; cat > /lab/password"], data=password.encode())
            docker_exec(["sh", "-c", "printf '#!/bin/sh\ncat /lab/password\n' > /lab/askpass; chmod 700 /lab/askpass"])
            docker_exec(["sh", "/lab/setup.sh"])

        inspection = json.loads(run(["docker", "inspect", container]).stdout)[0]
        if inspection["Config"]["Labels"].get("nyaterm.test") != "issue-1387":
            raise RuntimeError("refusing to use a container without the fixture label")
        ports = inspection["NetworkSettings"]["Ports"]
        for port in ["2222/tcp", "2223/tcp"]:
            if len(ports[port]) != 1 or ports[port][0]["HostIp"] != "127.0.0.1":
                raise RuntimeError("fixture ports must be bound only to IPv4 loopback")
        password = docker_exec(["cat", "/lab/password"]).stdout.decode()
        docker_exec(["chpasswd"], data=f"fixture:{password}\n".encode())
        docker_exec(["sh", "-c", "umask 077; cat > /lab/password"], data=password.encode())
        public = docker_exec(["cat", "/lab/host_ed25519.pub"]).stdout.decode().split()[1]
        docker_exec(["sh", "-c", "cat > /lab/known_hosts-standard"],
                    data=f"standard-fixture ssh-ed25519 {public}\n".encode())
        report = {
            "image": inspection["Image"],
            "packages": docker_exec(["rpm", "-q", "openssh", "openssh-server", "openssl"]).stdout.decode().splitlines(),
            "algorithms": {},
            "checks": {},
        }
        for kind in ["kex", "key", "cipher", "mac"]:
            names = docker_exec(["ssh", "-Q", kind]).stdout.decode().splitlines()
            report["algorithms"][kind] = [name for name in names if "sm" in name]

        common = [
            "-F", "/dev/null", "-p", "2223",
            "-o", "ConnectTimeout=10", "-o", "HostKeyAlias=gm-fixture",
            "-o", "UserKnownHostsFile=/lab/known_hosts", "-o", "StrictHostKeyChecking=yes",
            "-o", "KexAlgorithms=sm2-sm3", "-o", "HostKeyAlgorithms=sm2",
            "-o", "Ciphers=sm4-ctr", "-o", "MACs=hmac-sm3",
            "-o", "PubkeyAcceptedAlgorithms=sm2",
        ]
        password_client = [
            "docker", "exec", "-e", "SSH_ASKPASS=/lab/askpass",
            "-e", "SSH_ASKPASS_REQUIRE=force", "-e", "DISPLAY=fixture", container,
        ]
        result = run(password_client + [
            "ssh", "-vv", "-F", "/dev/null", "-p", "2222",
            "-o", "HostKeyAlias=standard-fixture",
            "-o", "UserKnownHostsFile=/lab/known_hosts-standard",
            "-o", "StrictHostKeyChecking=yes", "-o", "RekeyLimit=16K",
            "-o", "PreferredAuthentications=password", "-o", "PubkeyAuthentication=no",
            "fixture@127.0.0.1", "dd if=/dev/zero bs=1024 count=256 2>/dev/null",
        ])
        assert result.stdout == bytes(256 * 1024)
        standard_newkeys = result.stderr.count(b"SSH2_MSG_NEWKEYS received")
        assert standard_newkeys >= 2
        report["checks"]["reference_standard_rekey"] = {
            "status": "passed", "newkeys_received": standard_newkeys,
            "bytes": len(result.stdout),
        }
        print("Verifying GM password login and capturing the public handshake", flush=True)
        result = run(password_client + [
            "ssh", *common,
            "-o", "ProxyCommand=python3 /lab/capture_proxy.py /lab/handshake.json",
            "-o", "PreferredAuthentications=password", "-o", "PubkeyAuthentication=no",
            "fixture@127.0.0.1", "printf gm-password-ok",
        ])
        assert result.stdout == b"gm-password-ok"
        report["checks"]["reference_password"] = "passed"
        handshake = json.loads(docker_exec(["cat", "/lab/handshake.json"]).stdout)
        (output / "handshake.json").write_text(json.dumps(handshake, indent=2) + "\n")

        key_options = ["-o", "BatchMode=yes", "-o", "IdentitiesOnly=yes",
                       "-o", "PreferredAuthentications=publickey", "-i", "/lab/client_sm2"]
        result = docker_exec([
            "ssh", *common, *key_options, "fixture@127.0.0.1", "printf gm-publickey-ok",
        ])
        assert result.stdout == b"gm-publickey-ok"
        report["checks"]["reference_sm2_publickey"] = "passed"

        print("Verifying GM rekey and SFTP round trip", flush=True)
        result = docker_exec([
            "ssh", "-vv", *common, *key_options, "-o", "RekeyLimit=16K",
            "fixture@127.0.0.1", "dd if=/dev/zero bs=1024 count=256 2>/dev/null",
        ], check=False)
        newkeys = result.stderr.count(b"SSH2_MSG_NEWKEYS received")
        rekey_passed = result.returncode == 0 and result.stdout == bytes(256 * 1024) and newkeys >= 2
        report["checks"]["reference_original_rekey"] = {
            "status": "passed" if rekey_passed else "failed",
            "exit_code": result.returncode, "newkeys_received": newkeys,
            "bytes": len(result.stdout), "expected_bytes": 256 * 1024,
        }
        (output / "reference-rekey.log").write_bytes(result.stderr)
        if not rekey_passed:
            server_log = docker_exec(["cat", "/lab/sshd-gm.log"]).stdout
            if b"unknown kex type 10" not in server_log:
                raise RuntimeError("unexpected failure in original GM server rekey")
            report["checks"]["reference_original_rekey"]["status"] = "known_server_defect"
        (output / "server-original.log").write_bytes(docker_exec(["cat", "/lab/sshd-gm.log"]).stdout)
        print("Building isolated server with the missing rekey callback restored", flush=True)
        run(["docker", "cp", str(FIXTURE) + "/.", container + ":/lab"])
        build = docker_exec(["sh", "/lab/fix-rekey.sh"], timeout=1200)
        (output / "server-build.log").write_bytes(build.stdout + build.stderr)
        vector = docker_exec(["/lab/kap_reference"]).stdout.decode().strip()
        assert vector == "41a59fc645a0db17e18c212b4543c1991ba2b2fbb49f7e850c7d9726688c4c1c"
        report["checks"]["independent_kap_vector"] = vector
        docker_exec(["sh", "-c", "kill $(cat /lab/sshd-gm.pid); sed 's/LogLevel VERBOSE/LogLevel DEBUG1/' /lab/sshd-gm.conf > /lab/sshd-fixed.conf; printf '\nRekeyLimit 16K\n' >> /lab/sshd-fixed.conf"])
        docker_exec(["/root/rpmbuild/BUILD/openssh-9.3p2/sshd", "-f", "/lab/sshd-fixed.conf", "-E", "/lab/sshd-fixed.log"])
        result = docker_exec([
            "ssh", "-vv", *common, *key_options, "-o", "RekeyLimit=16K",
            "fixture@127.0.0.1", "dd if=/dev/zero bs=1024 count=256 2>/dev/null",
        ])
        assert result.stdout == bytes(256 * 1024)
        newkeys = result.stderr.count(b"SSH2_MSG_NEWKEYS received")
        assert newkeys >= 2
        report["checks"]["reference_fixed_rekey"] = {"status": "passed", "newkeys_received": newkeys}
        (output / "reference-fixed-rekey.log").write_bytes(result.stderr)
        payload = bytes(range(256)) * 1024
        docker_exec(["sh", "-c", "cat > /lab/payload"], data=payload)
        # sftp uses -P for the port, whereas ssh uses -p.
        sftp_options = common.copy()
        sftp_options[sftp_options.index("-p")] = "-P"
        docker_exec([
            "sftp", *sftp_options, *key_options, "-b", "-", "fixture@127.0.0.1",
        ], data=b"put /lab/payload /home/fixture/roundtrip\nget /home/fixture/roundtrip /lab/roundtrip\nrm /home/fixture/roundtrip\n")
        downloaded = docker_exec(["cat", "/lab/roundtrip"]).stdout
        assert downloaded == payload
        report["checks"]["reference_sftp"] = {"bytes": len(payload), "sha256": hashlib.sha256(payload).hexdigest()}

        environment = os.environ.copy()
        environment.pop("NYATERM_TEST_SFTP_GM", None)
        environment.update({
            "NYATERM_GM_PASSWORD": password,
            "NYATERM_GM_HOST_KEY": docker_exec(["cat", "/lab/host_sm2.pub"]).stdout.decode().split()[1],
            "NYATERM_GM_PRIVATE_KEY": docker_exec(["cat", "/lab/client_sm2"]).stdout.decode(),
            "NYATERM_GM_ENCRYPTED_KEY": docker_exec(["cat", "/lab/client_sm2_encrypted"]).stdout.decode(),
            "NYATERM_GM_KEY_PASSPHRASE": password,
            "NYATERM_GM_BASELINE_KEY": public,
            "NYATERM_GM_BASELINE_PORT": ports["2222/tcp"][0]["HostPort"],
            "NYATERM_GM_PORT": ports["2223/tcp"][0]["HostPort"],
            "NYATERM_TEST_SFTP_KEY": public,
            "NYATERM_TEST_SFTP_HOST": "127.0.0.1",
            "NYATERM_TEST_SFTP_PORT": ports["2222/tcp"][0]["HostPort"],
            "NYATERM_TEST_SFTP_USERNAME": "fixture",
            "NYATERM_TEST_SFTP_PASSWORD": password,
            "NYATERM_TEST_SFTP_ROOT": "/home/fixture",
        })
        report["checks"]["nyaterm_transport"] = cargo([
            "test", "-p", "nyaterm-transport", "--test", "ssh_gm_live", "--locked",
            "--", "--ignored", "--nocapture",
        ], environment, "transport")
        report["checks"]["nyaterm_standard_sftp"] = cargo([
            "test", "-p", "nyaterm-files", "--test", "sftp_service_e2e", "--locked",
            "sftp_service_round_trips_file_manager_operations", "--", "--ignored", "--exact",
        ], environment, "sftp")
        environment["NYATERM_TEST_SFTP_PORT"] = ports["2223/tcp"][0]["HostPort"]
        environment["NYATERM_TEST_SFTP_GM"] = "1"
        environment["NYATERM_TEST_SFTP_KEY"] = environment["NYATERM_GM_HOST_KEY"]
        report["checks"]["nyaterm_gm_sftp"] = cargo([
            "test", "-p", "nyaterm-files", "--test", "sftp_service_e2e", "--locked",
            "sftp_service_round_trips_file_manager_operations", "--", "--ignored", "--exact",
        ], environment, "gm-sftp")
        (output / "server-gm.log").write_bytes(docker_exec(["cat", "/lab/sshd-fixed.log"]).stdout)
        (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps(report, indent=2), flush=True)
        print(f"Public handshake and test logs: {output}", flush=True)
    finally:
        if created:
            run(["docker", "rm", "-f", container])
        elif args.container:
            # Leave the caller-owned fixture running, but erase the askpass secret.
            docker_exec(["rm", "-f", "/lab/password"])


if __name__ == "__main__":
    main()
