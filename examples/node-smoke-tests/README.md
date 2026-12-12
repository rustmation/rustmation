# Node smoke test flows

Import these flow bundles using **Flows → Import JSON** or **Environments → Flow bundles → Import bundle**.

## SSH Command loopback fixture

Set up the following before importing [`26-ssh-command-loopback.json`](26-ssh-command-loopback.json):

1. Use a loopback SSH test server reachable from the worker. In **Credentials**, create exactly one **SFTP** credential named `Node Smoke Tests · ssh-command fixture`. Enter the fixture host, port, username, password, and its actual SHA-256 host key fingerprint (`SHA256:…`). The bundle resolves the credential by type and exact name at import.
2. Add this entry to the operator's SSH approvals file. Replace the placeholders with your tenant ID, the new credential's ID, and the fixture's connection details. If needed, look up the IDs with `AuthService.GetCurrentUser` and `CredentialService.ListCredentials`.

   ```json
   [
     {
       "operation": "node-smoke-test-ssh",
       "tenantId": "<tenant UUID>",
       "credentialId": "<SFTP credential UUID>",
       "host": "127.0.0.1",
       "port": 18477,
       "username": "<fixture username>",
       "fingerprint": "<fixture SHA256 fingerprint>",
       "command": "printf 'ssh smoke stdout\\n'; printf 'ssh smoke stderr\\n' >&2; exit 7",
       "timeoutSeconds": 10
     }
   ]
   ```

3. Set `WORMATION_SSH_COMMANDS_FILE` to the approvals file's path and restart the server and worker so both load it. For local `just dev`, set it in the repository's `.env`. For containers, set it in both service environments to the path of the mounted file inside the containers.
4. Import the bundle and execute it with no input. The SSH node should succeed and emit `exitCode: 7`, `stdout: "ssh smoke stdout\n"`, and `stderr: "ssh smoke stderr\n"`.

If import reports `configure exactly one "sftp" credential`, check the credential's type and name in the current tenant. If it reports that SSH Command requires operator approvals, check that the server loaded a non-empty `WORMATION_SSH_COMMANDS_FILE` at startup.
