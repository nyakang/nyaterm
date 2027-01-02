# SSH Docker Relay

Both the global switch and the SSH connection switch must be on. The
connection switch defaults to off. Only the legacy relay strategy opts in.
Disabled connections use native Docker without starting any relay services.
An initially enabled session blocks managed pulls while the relay starts in
the background. The SSH prompt does not wait for Docker discovery or forwarding.
For a live switch, Docker may still connect directly until the remote host
confirms the pending route. Wait for the session's ready notice before pulling.
A failed route update leaves the previous routing state uncertain. Reconnect
before pulling if the session reports a route or shutdown failure.

Integrated Bash, Zsh and Fish sessions register a prompt and pre-command hook.
Until the first activation, no route directory or SSH relay service is created
and Docker and sudo keep their native command resolution. The hook installs
session-local functions when a route appears, respecting existing functions
and aliases. The functions read the route on each managed pull. A pending
route blocks pulls during startup. Disabling writes an explicit `off` marker,
removes the wrappers at the next hook and lets active transfers finish.
Each activation has a distinct generation. Disabling retires it permanently,
including new requests on existing HTTP connections. Re-enabling creates a fresh
socket. Older sessions need one reconnect.

## Sudo and permission boundaries

The supported forms are `sudo docker pull IMAGE`, `sudo docker image pull IMAGE`
and `sudo docker compose pull`. They require a local Docker Engine, curl with
Unix socket support, and public images with tags. The unprivileged shell obtains
a temporary mapping over the private session socket. System sudo runs each
Docker pull, tag and image removal independently. Policies must permit those
commands and sudo may prompt more than once. No privileged daemon connection
is forwarded to the login user. A tag failure retains the downloaded reference
and reports its name.

The Compose convenience form uses `docker compose config --images` as the login
user and pulls the resulting list sequentially. It does not implement service
selection, per-service platform, build, pull policies, private registry
credentials or Compose progress. Extra arguments to the supported forms are
rejected. Other spellings such as `sudo -u ...`, `command sudo`, `sudo -i`
and scripts outside the integrated shell use native command resolution.

## Native repository digests

The SSH relay pulls through a temporary repository. The Engine tag API
creates a tag in the original repository but does not guarantee that it also
creates a canonical digest reference there. The relay verifies the image ID
before removing the temporary tag. A successful tag pull does not guarantee
that a subsequent offline lookup by digest will work.

Classic Docker stores manage tags and canonical references separately.
Containerd-backed engines can derive digested references from the target
descriptor. Detect the actual result through local Engine image inspection.
Neither the storage driver name nor the Engine version proves support.

The relay observes Docker-Content-Digest on successful manifest requests
for the requested tag. This can identify an OCI index or a single manifest.
Child manifest, config and layer digests must not replace it. The header
is a comparison value, not independent verification of the response bytes.

After cleanup, the bounded read-only check logs stage `repo_digest`.
`verified` requires the original tag to still have the expected image ID,
a matching original repository and root digest, a consistent descriptor
digest when present, and a successful lookup by that canonical reference
with the same image ID. Missing or conflicting observations are inconclusive.
Never synthesize RepoDigests, leave temporary tags, or contact the original
registry to repair metadata. Digest-pinned pulls require native Docker. Disable the relay for that connection
and reconnect to use them.

Some engines expose a digest only for the temporary repository. The
restored tag can already have an empty `RepoDigests` list before cleanup.
Keeping the temporary reference cannot make the original repository's
digest resolvable. Applications that require a pinned reference should
use a native pull by digest.

## Agent and MCP execution

Managed SSH terminal commands use the global switch and the selected server's
opt-in. Interactive execution needs the integrated shell. Background SSH exec
creates a job-scoped route on its own SSH lease, including for saved targets.
A missing route, mismatched context or failed startup stops the managed pull.
The Docker panel and tools outside NyaTerm's terminal execution APIs are unchanged.

Use standalone literal commands such as `docker pull alpine`, `docker image pull nginx`
or `docker compose pull`. The automation parser is deliberately limited. It does
not evaluate scripts, dynamically constructed names, aliases or custom endpoints.
It is not a sandbox for arbitrary shell programs.

Managed SSH sudo pulls require one-time approval and run with `sudo -n`.
No password is requested by the helper. The server must already authorize the
individual Docker operations. For the relay path these are pull, tag and removal
of the temporary reference. Bare `sudo docker compose pull` resolves images as
the login user and pulls public tagged images individually. Extra sudo options
other than `-n`, service filters for sudo, and digest references are unsupported
in this path. Manual interactive sudo retains its existing password prompt.
