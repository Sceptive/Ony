# SPDX-License-Identifier: GPL-2.0-or-later
#
# Where scripts/release-linux.sh builds the packages of the architecture its machine is not, run
# under QEMU. What Ony builds with (build/deps.env, rust-toolchain.toml) and the packaging tools;
# the source is mounted, not copied in. Ubuntu 24.04 is what decides which glibc those packages
# need. A new version here is a deps/ change: the version and its sha256s from the release page.
FROM ubuntu:24.04
ARG TARGETARCH
ENV DEBIAN_FRONTEND=noninteractive RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
RUN apt-get update -qq && apt-get install -y -qq ca-certificates curl git file openssl appstream rustup
COPY rust-toolchain.toml build/deps.env /ony/
COPY scripts/install-deps.sh /ony/scripts/
RUN mkdir -p /ony/build && mv /ony/deps.env /ony/build/ && cd /ony \
    && rustup toolchain install "$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)" \
        --no-self-update --profile minimal --component rustfmt --component clippy \
    && scripts/install-deps.sh && chmod -R a+rX /opt/rustup
# linuxdeploy is unpacked here: an AppImage carries a mark in its ELF header that keeps the
# kernel from handing it to QEMU, so the mark is cleared (after the checksum) to run it once.
RUN set -eu; case "$TARGETARCH" in \
        amd64) a=x86_64; n=x86_64; \
            ls=c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d; \
            ns=494554fc9105c0bcea5c5e8e6cb9b4ac155ff5b22f27501c9e9e8d8803ca1c15 ;; \
        arm64) a=aarch64; n=arm64; \
            ls=620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff; \
            ns=c8fbda66464c76d0dff238ac6edbca5d818c14b333a10611f7dd9a492b7cefde ;; \
        *) echo "no packaging tools pinned for $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    mkdir -p /opt/linuxdeploy; cd /opt/linuxdeploy; \
    curl -fsSL --proto '=https' -o image "https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-$a.AppImage"; \
    curl -fsSL --proto '=https' -o nfpm.tar.gz "https://github.com/goreleaser/nfpm/releases/download/v2.49.2/nfpm_2.49.2_Linux_$n.tar.gz"; \
    printf '%s  image\n%s  nfpm.tar.gz\n' "$ls" "$ns" | sha256sum -c -; \
    tar -xzf nfpm.tar.gz -C /usr/local/bin nfpm; \
    printf '\0\0\0' | dd of=image bs=1 seek=8 conv=notrunc status=none; \
    chmod +x image; ./image --appimage-extract >/dev/null; rm image nfpm.tar.gz; \
    chmod -R a+rX squashfs-root
ENV LINUXDEPLOY=/opt/linuxdeploy/squashfs-root/AppRun NFPM=/usr/local/bin/nfpm
