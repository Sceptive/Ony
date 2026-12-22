# Passbolt fixtures

`vault.json` is what a Passbolt CE server (the `passbolt/passbolt:latest-ce` image of
December 2026, started by `scripts/passbolt-test-server.sh`) sent after a GPGAuth sign-in:

- `resources`: `GET /resources.json?contain[secret]=1&contain[resource-type]=1`
- `folders`: `GET /folders.json`
- `metadata_keys`: `GET /metadata/keys.json?contain[metadata_private_keys]=1`

`private.asc` is the account's OpenPGP key. Its passphrase is `ony-fixture`: the account and
the server existed only to make these files, and both are gone.

The resources:

| Name | Format | Made by |
|---|---|---|
| web-01 | v4, password and description, in the folder Servers | `scripts/passbolt-test-account.py` (GnuPG) |
| The box | v4, password alone | `scripts/passbolt-test-account.py` (GnuPG) |
| db-01 | v5, metadata for the person's key | `scripts/passbolt-test-account.py` (GnuPG) |
| mail-01 | v5, metadata for the shared metadata key | `scripts/passbolt-test-account.py` (GnuPG) |
| cli-01 | v5, metadata for the person's key | go-passbolt-cli 0.5.4, Passbolt's command line client |

Each password is the resource's name followed by `-secret`, except The box's, `box-secret`.

`gpgauth-token.asc` is a GPGAuth sign-in token as a Passbolt server sends it, encrypted for the
key by GnuPG: the app's tests answer a sign-in with it. It decrypts to
`gpgauthv1.3.0|36|0d6a2c1e-2a3b-4c5d-8e9f-001122334455|gpgauthv1.3.0`.
