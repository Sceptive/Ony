# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Makes a Bitwarden account on a test server (Vaultwarden), with its keys made the way
# Bitwarden's own clients make them: an organization with a collection, the personal API key,
# and a few items, written in OUTDIR (apikey, and kdf). Independent of Ony's own code, so that
# Ony's tests do not check its decryption only against its own encryption.
#
#   scripts/bitwarden-test-account.py SERVER EMAIL PASSWORD_FILE OUTDIR [--argon2] [--no-items]
#
# Needs Python 3 with the cryptography package. Only for test servers on this machine.
import base64
import hashlib
import hmac
import json
import os
import sys
import urllib.error
import urllib.parse
import urllib.request
import uuid

from cryptography.hazmat.primitives import hashes, padding, serialization
from cryptography.hazmat.primitives.asymmetric import padding as apad
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
from cryptography.hazmat.primitives.kdf.argon2 import Argon2id
from cryptography.hazmat.primitives.kdf.hkdf import HKDFExpand

HEADERS = {"Bitwarden-Client-Name": "cli", "Bitwarden-Client-Version": "2026.11.2", "Device-Type": "24"}


def b64(x):
    return base64.b64encode(x).decode()


def encrypt(data, key):
    """An EncString of type 2 (AES-256-CBC, HMAC-SHA256) with a 64-byte key."""
    iv = os.urandom(16)
    padder = padding.PKCS7(128).padder()
    plain = padder.update(data) + padder.finalize()
    enc = Cipher(algorithms.AES(key[:32]), modes.CBC(iv)).encryptor()
    ct = enc.update(plain) + enc.finalize()
    mac = hmac.new(key[32:], iv + ct, hashlib.sha256).digest()
    return f"2.{b64(iv)}|{b64(ct)}|{b64(mac)}"


def call(server, method, path, body=None, form=None, token=None):
    headers = dict(HEADERS)
    data = None
    if form is not None:
        data = urllib.parse.urlencode(form).encode()
        headers["content-type"] = "application/x-www-form-urlencoded"
    if body is not None:
        data = json.dumps(body).encode()
        headers["content-type"] = "application/json"
    if token:
        headers["authorization"] = "Bearer " + token
    req = urllib.request.Request(server + path, data, headers, method=method)
    try:
        text = urllib.request.urlopen(req).read()
    except urllib.error.HTTPError as e:
        sys.exit(f"{method} {path}: {e.code} {e.read()[:300]!r}")
    try:
        return json.loads(text or b"null")
    except ValueError:
        return text.decode()


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    flags = {a for a in sys.argv[1:] if a.startswith("--")}
    server, email, pwfile, outdir = args
    password = open(pwfile).read().strip().encode()
    email = email.strip().lower()
    if "--argon2" in flags:
        kdf = {"kdf": 1, "kdfIterations": 3, "kdfMemory": 64, "kdfParallelism": 4}
        salt = hashlib.sha256(email.encode()).digest()
        master = Argon2id(salt=salt, length=32, iterations=3, lanes=4, memory_cost=64 * 1024).derive(password)
    else:
        kdf = {"kdf": 0, "kdfIterations": 600000}
        master = hashlib.pbkdf2_hmac("sha256", password, email.encode(), 600000, 32)
    hashed = b64(hashlib.pbkdf2_hmac("sha256", master, password, 1, 32))
    stretched = HKDFExpand(hashes.SHA256(), 32, b"enc").derive(master) + HKDFExpand(hashes.SHA256(), 32, b"mac").derive(master)

    user_key = os.urandom(64)
    private = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    public_der = private.public_key().public_bytes(serialization.Encoding.DER, serialization.PublicFormat.SubjectPublicKeyInfo)
    private_der = private.private_bytes(serialization.Encoding.DER, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
    token = call(server, "POST", "/identity/accounts/register/send-verification-email",
                 body={"email": email, "name": "Ony Test", "receiveMarketingEmails": False})
    call(server, "POST", "/identity/accounts/register/finish", body={
        "email": email, "emailVerificationToken": str(token).strip().strip('"'), "masterPasswordHash": hashed,
        "masterPasswordHint": None, "userSymmetricKey": encrypt(user_key, stretched), **kdf,
        "userAsymmetricKeys": {"publicKey": b64(public_der), "encryptedPrivateKey": encrypt(private_der, user_key)}})

    access = call(server, "POST", "/identity/connect/token", form={
        "grant_type": "password", "username": email, "password": hashed, "scope": "api offline_access",
        "client_id": "cli", "deviceType": "24", "deviceIdentifier": str(uuid.uuid4()), "deviceName": "ony-test"})["access_token"]
    me = call(server, "GET", "/api/accounts/profile", token=access)

    org_key = os.urandom(64)
    org_private = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    sealed_org_key = "4." + b64(private.public_key().encrypt(org_key, apad.OAEP(apad.MGF1(hashes.SHA1()), hashes.SHA1(), None)))
    org = call(server, "POST", "/api/organizations", token=access, body={
        "name": "Ony Team", "billingEmail": email, "planType": 0, "key": sealed_org_key,
        "collectionName": encrypt(b"Infrastructure", org_key),
        "keys": {"publicKey": b64(org_private.public_key().public_bytes(serialization.Encoding.DER, serialization.PublicFormat.SubjectPublicKeyInfo)),
                 "encryptedPrivateKey": encrypt(org_private.private_bytes(serialization.Encoding.DER, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()), org_key)}})

    if "--no-items" not in flags:
        folder = call(server, "POST", "/api/folders", token=access, body={"name": encrypt(b"Servers", user_key)})
        collection = call(server, "GET", f"/api/organizations/{org['id']}/collections", token=access)["data"][0]["id"]

        def item(name, user, secret, uri, key, folder_id=None, org_id=None, deleted=False):
            item_key = os.urandom(64)
            e = lambda s: encrypt(s.encode(), item_key) if s is not None else None
            body = {"type": 1, "name": e(name), "notes": None, "favorite": False, "key": encrypt(item_key, key),
                    "folderId": folder_id, "organizationId": org_id,
                    "login": {"username": e(user), "password": e(secret), "uris": [{"uri": e(uri), "match": None}] if uri else []}}
            if org_id:
                made = call(server, "POST", "/api/ciphers/create", token=access, body={"cipher": body, "collectionIds": [collection]})
            else:
                made = call(server, "POST", "/api/ciphers", token=access, body=body)
            if deleted:
                call(server, "PUT", f"/api/ciphers/{made['id']}/delete", token=access)

        item("web-01", "ops", "web-01-secret", "ssh://web-01.example.test", user_key, folder_id=folder["id"])
        item("The box", "admin", "box-secret", None, user_key)
        item("db-01", "dba", "db-01-secret", "https://db-01.example.test", org_key, org_id=org["id"])
        item("Deleted", "gone", "gone-secret", None, user_key, deleted=True)

    key = call(server, "POST", "/api/accounts/api-key", token=access, body={"masterPasswordHash": hashed})
    old = os.umask(0o077)
    with open(os.path.join(outdir, "apikey"), "w") as f:
        json.dump({"clientId": "user." + me["id"], "clientSecret": key["apiKey"]}, f)
    os.umask(old)


if __name__ == "__main__":
    main()
