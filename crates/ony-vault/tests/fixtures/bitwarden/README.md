# Bitwarden fixtures

What a Vaultwarden 1.38.0 server sent to a personal-API-key sign-in (`token`, without the
access token) and to `/api/sync` (`sync`, without domains, policies and sends), for two
throwaway accounts on a test server that no longer exists:

- `pbkdf2.json`: `fixture-pbkdf2@example.test`, PBKDF2-SHA256 with 600,000 iterations. A folder
  "Servers", the logins "web-01" (in it) and "The box", a secure note, a login in the trash,
  and the login "db-01" in the organization "Ony Team".
- `argon2.json`: `fixture-argon2@example.test`, Argon2id (3 iterations, 64 MiB, 4 lanes), with
  the login "argon-box".

The master password of both is `ony-fixture`, for tests only. The accounts were registered by
`scripts/bitwarden-test-account.py --no-items`; every item, folder and the organization's
item were created by Bitwarden's own command line client, `bw` 2026.11.2, which also signed
in and unlocked both accounts, so the keys are as Bitwarden makes them.
