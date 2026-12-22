# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Sets up a Passbolt account on a test server, independently of Ony's own code: the user's
# OpenPGP key (made by GnuPG, with the passphrase in PASSPHRASE_FILE), the end of its setup,
# the organization's shared metadata key, v5 resources turned on, a folder and one resource of
# each kind Ony reads: v4 with a password and description, v4 with a password alone, v5 whose
# metadata is for the user, and v5 whose metadata is for the shared key.
#
#   scripts/passbolt-test-account.py SERVER SETUP_URL EMAIL PASSPHRASE_FILE OUTDIR [--no-items]
#
# Writes OUTDIR/private.asc (the armored private key). Needs Python 3 and gpg. Only for test
# servers on this machine: it does not check the server's certificate.
import json
import os
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import uuid

CTX = ssl._create_unverified_context()
# Keys without GnuPG's AEAD feature, as Passbolt's extension makes them: GnuPG 2.4 and later
# encrypt to a key that has it in their own OCB format (LibrePGP), which Passbolt's clients do
# not write.
PREFS = ["--default-preference-list", "AES256 AES192 AES SHA512 SHA256 ZLIB ZIP Uncompressed"]


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    flags = {a for a in sys.argv[1:] if a.startswith("--")}
    server, setup_url, email, pwfile, outdir = args
    home = os.path.join(outdir, "gnupg")
    os.makedirs(home, mode=0o700, exist_ok=True)
    env = dict(os.environ, GNUPGHOME=home)

    def gpg(*a, data=b"", e=env, passphrase=True):
        secret = ["--passphrase-file", pwfile] if passphrase else ["--passphrase", ""]
        return subprocess.run(["gpg", "--batch", "--yes", "--pinentry-mode", "loopback", *secret, *a],
                              input=data, capture_output=True, env=e, check=True).stdout

    def call(method, path, body=None, token=None):
        headers = {"content-type": "application/json"}
        if token:
            headers["authorization"] = "Bearer " + token
        req = urllib.request.Request(server + path, json.dumps(body).encode() if body is not None else None, headers, method=method)
        try:
            return json.loads(urllib.request.urlopen(req, context=CTX).read())
        except urllib.error.HTTPError as e:
            sys.exit(f"{method} {path}: {e.code} {e.read()[:500]!r}")

    def seal(text, to, e=env, passphrase=True, signer=email):
        return gpg("--trust-model", "always", "--armor", "--sign", "--encrypt", "-r", to, "-u", signer,
                   data=text.encode(), e=e, passphrase=passphrase).decode()

    gpg(*PREFS, "--quick-gen-key", f"Ony Test <{email}>", "rsa3072", "sign,encrypt", "never")
    public = gpg("--armor", "--export", email).decode()
    old = os.umask(0o077)
    with open(os.path.join(outdir, "private.asc"), "wb") as f:
        f.write(gpg("--armor", "--export-secret-keys", email))
    os.umask(old)
    user_id, token = setup_url.rstrip("/").split("/")[-2:]
    call("POST", f"/setup/complete/{user_id}.json",
         {"authenticationtoken": {"token": token}, "gpgkey": {"armored_key": public}, "user": {"locale": "en-UK"}})

    server_key = call("GET", "/auth/verify.json")["body"]
    gpg("--import", data=server_key["keydata"].encode())
    challenge = json.dumps({"version": "1.0.0", "domain": server, "verify_token": str(uuid.uuid4()),
                            "verify_token_expiry": int(time.time()) + 120})
    answer = call("POST", "/auth/jwt/login.json", {"user_id": user_id, "challenge": seal(challenge, server_key["fingerprint"])})
    access = json.loads(gpg("--decrypt", data=answer["body"]["challenge"].encode()))["access_token"]

    # The shared metadata key: an OpenPGP key without a passphrase, sealed for the server and
    # for the user.
    meta_home = tempfile.mkdtemp()
    menv = dict(os.environ, GNUPGHOME=meta_home)
    gpg(*PREFS, "--quick-gen-key", "Passbolt Metadata Key <no-reply@passbolt.com>", "rsa3072", "sign,encrypt", "never", e=menv, passphrase=False)
    meta_public = gpg("--armor", "--export", e=menv, passphrase=False).decode()
    meta_private = gpg("--armor", "--export-secret-keys", e=menv, passphrase=False).decode()
    meta_fp = subprocess.run(["gpg", "--with-colons", "--list-keys"], capture_output=True, env=menv).stdout.decode().split("fpr:::::::::")[1].split(":")[0]
    inner = json.dumps({"object_type": "PASSBOLT_METADATA_PRIVATE_KEY", "domain": server, "fingerprint": meta_fp,
                        "armored_key": meta_private, "passphrase": ""})
    meta = call("POST", "/metadata/keys.json", {"armored_key": meta_public, "fingerprint": meta_fp, "metadata_private_keys": [
        {"user_id": None, "data": seal(inner, server_key["fingerprint"])}, {"user_id": user_id, "data": seal(inner, email)}]}, token=access)["body"]
    call("POST", "/metadata/types/settings.json", {
        "default_resource_types": "v5", "default_folder_type": "v4", "default_tag_type": "v4", "default_comment_type": "v4",
        "allow_creation_of_v5_resources": True, "allow_creation_of_v5_folders": False, "allow_creation_of_v5_tags": False,
        "allow_creation_of_v5_comments": False, "allow_creation_of_v4_resources": True, "allow_creation_of_v4_folders": True,
        "allow_creation_of_v4_tags": True, "allow_creation_of_v4_comments": True, "allow_v5_v4_downgrade": False,
        "allow_v4_v5_upgrade": False}, token=access)
    if "--no-items" in flags:
        return

    types = {t["slug"]: t["id"] for t in call("GET", "/resource-types.json", token=access)["body"]}
    me = call("GET", "/users/me.json", token=access)["body"]
    folder = call("POST", "/folders.json", {"name": "Servers"}, token=access)["body"]["id"]

    def v4(slug, name, user, secret, uri, folder_id=None):
        plain = json.dumps({"password": secret, "description": "made for Ony's tests"}) if slug == "password-and-description" else secret
        call("POST", "/resources.json", {"name": name, "username": user, "uri": uri, "resource_type_id": types[slug],
             "folder_parent_id": folder_id, "secrets": [{"data": seal(plain, email)}]}, token=access)

    def v5(name, user, secret, uri, shared):
        metadata = json.dumps({"object_type": "PASSBOLT_RESOURCE_METADATA", "resource_type_id": types["v5-default"],
                               "name": name, "username": user, "uris": [uri], "description": ""})
        if shared:
            # Encrypted for the metadata key, signed by the user.
            subprocess.run(["gpg", "--batch", "--import"], input=meta_public.encode(), env=env, capture_output=True, check=True)
        sealed = seal(metadata, meta_fp if shared else email)
        call("POST", "/resources.json", {"resource_type_id": types["v5-default"], "metadata": sealed,
             "metadata_key_id": meta["id"] if shared else me["gpgkey"]["id"], "metadata_key_type": "shared_key" if shared else "user_key",
             "secrets": [{"data": seal(json.dumps({"object_type": "PASSBOLT_SECRET_DATA", "password": secret, "description": ""}), email)}]},
             token=access)

    v4("password-and-description", "web-01", "ops", "web-01-secret", "ssh://web-01.example.test", folder)
    v4("password-string", "The box", "admin", "box-secret", "")
    v5("db-01", "dba", "db-01-secret", "https://db-01.example.test", shared=False)
    v5("mail-01", "postmaster", "mail-01-secret", "https://mail.example.test", shared=True)


if __name__ == "__main__":
    main()
