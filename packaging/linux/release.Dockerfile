# SPDX-License-Identifier: GPL-2.0-or-later
#
# Where scripts/release-linux.sh builds the Linux packages, of every architecture: this machine's
# natively, the other one under QEMU. What Ony builds with (build/deps.env, rust-toolchain.toml)
# and the packaging tools; the source is mounted, not copied in.
#
# Ubuntu 22.04 is what decides which glibc the packages need: 2.35, LINUX_RELEASE_GLIBC in
# build/deps.env, which scripts/package-linux.sh holds them to. It is the oldest Ubuntu LTS in
# standard support, which the AppImage catalog tests on. Move it on, together with that value,
# when 22.04 leaves standard support (April 2027).
#
# A new version here is a deps/ change: the version and its sha256s from the release page.
FROM ubuntu:22.04
ARG TARGETARCH
ENV DEBIAN_FRONTEND=noninteractive RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN apt-get update -qq && apt-get install -y -qq ca-certificates curl git file openssl appstream \
        build-essential pkg-config cmake ninja-build
# Rust's installer: 22.04 has no rustup package. The toolchain itself is rust-toolchain.toml's.
RUN set -eu; case "$TARGETARCH" in \
        amd64) t=x86_64-unknown-linux-gnu; s=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13 ;; \
        arm64) t=aarch64-unknown-linux-gnu; s=62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125 ;; \
        *) echo "no rustup pinned for $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    cd /tmp; curl -fsSL --proto '=https' -o rustup-init "https://static.rust-lang.org/rustup/archive/1.29.4/$t/rustup-init"; \
    printf '%s  rustup-init\n' "$s" | sha256sum -c -; \
    chmod +x rustup-init; ./rustup-init -y -q --no-modify-path --profile minimal --default-toolchain none; rm rustup-init
# FreeRDP 3, which 22.04 does not have (it has 2), from source: the version and sha256 of
# packaging/linux/app.ony.Ony.yml, so both packages carry the same. The libraries only, with
# what the RDP engine can use: sound through ALSA and PulseAudio, H.264 through FFmpeg,
# Kerberos, smart cards, Azure AD logins and clipboard files. Installed in /usr/local, where
# pkg-config and the loader look, and install-deps.sh then counts it as there.
RUN set -eu; \
    apt-get install -y -qq libssl-dev libjpeg-dev zlib1g-dev libasound2-dev libpulse-dev \
        libavcodec-dev libavutil-dev libswscale-dev libswresample-dev libusb-1.0-0-dev libkrb5-dev \
        libpcsclite-dev libcjson-dev libfuse3-dev libicu-dev; \
    cd /tmp; curl -fsSL --proto '=https' -o freerdp.tar.gz https://github.com/FreeRDP/FreeRDP/releases/download/3.33.1/freerdp-3.33.1.tar.gz; \
    printf '%s  freerdp.tar.gz\n' 4431bbf04d370545cfe2924b9d9f116b95c90c64ff156b2550bbaf82d34e7124 | sha256sum -c -; \
    tar -xzf freerdp.tar.gz; \
    cmake -G Ninja -S freerdp-3.33.1 -B freerdp-build -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX=/usr/local -DCMAKE_INSTALL_LIBDIR=lib \
        -DWITH_SERVER=OFF -DWITH_SAMPLE=OFF -DWITH_X11=OFF -DWITH_WAYLAND=OFF -DWITH_CLIENT_SDL=OFF \
        -DWITH_CUPS=OFF -DWITH_LIBSYSTEMD=OFF -DWITH_MANPAGES=OFF \
        -DWITH_ALSA=ON -DWITH_PULSE=ON -DWITH_FFMPEG=ON -DWITH_SWSCALE=ON -DWITH_KRB5=ON \
        -DWITH_PCSC=ON -DWITH_FUSE=ON -DWITH_CJSON_REQUIRED=ON; \
    cmake --build freerdp-build; cmake --install freerdp-build; ldconfig; \
    install -Dm644 freerdp-3.33.1/LICENSE /usr/local/share/doc/freerdp/copyright; \
    rm -rf freerdp.tar.gz freerdp-3.33.1 freerdp-build
COPY rust-toolchain.toml build/deps.env /ony/
COPY scripts/install-deps.sh /ony/scripts/
RUN mkdir -p /ony/build && mv /ony/deps.env /ony/build/ && cd /ony \
    && rustup toolchain install "$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)" \
        --profile minimal --component rustfmt --component clippy \
    && scripts/install-deps.sh && chmod -R a+rX /opt/rustup /opt/cargo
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
