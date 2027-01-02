# syntax = docker/dockerfile-upstream:1.22.0-labs

ARG RUST_IMAGE

ARG TOOLCHAIN

ARG PKG_GRANOLA
ARG PKG_PROVISIOND
ARG PKG_MODD
ARG PKG_NETWORKD
ARG PKG_APID
ARG PKG_AUTHD
ARG PKG_POWERD
ARG PKG_WORKLOADD
ARG PKG_TIMED
ARG PKG_CONSOLED
ARG PKG_MILLEFEUILLE

# ─────────────────────────────────────────────────────────────────────────────
# Import packages
# ─────────────────────────────────────────────────────────────────────────────
FROM ${PKG_GRANOLA} AS pkg-granola
FROM ${PKG_PROVISIOND} AS pkg-provisiond
FROM ${PKG_MODD} AS pkg-modd
FROM ${PKG_NETWORKD} AS pkg-networkd
FROM ${PKG_APID} AS pkg-apid
FROM ${PKG_AUTHD} AS pkg-authd
FROM ${PKG_POWERD} AS pkg-powerd
FROM ${PKG_WORKLOADD} AS pkg-workloadd
FROM ${PKG_TIMED} AS pkg-timed
FROM ${PKG_CONSOLED} AS pkg-consoled
FROM ${PKG_MILLEFEUILLE} AS pkg-millefeuille
FROM ${TOOLCHAIN} AS toolchain

# ─────────────────────────────────────────────────────────────────────────────
# Assemble rootfs
# ─────────────────────────────────────────────────────────────────────────────
FROM scratch AS rootfs-base

COPY --link --from=pkg-granola    /granola                       /rootfs/sbin/init
COPY --link --from=pkg-provisiond /provisiond                    /rootfs/sbin/provisiond
COPY --link --from=pkg-modd       /modd                          /rootfs/sbin/modd
COPY --link --from=pkg-networkd   /networkd                      /rootfs/sbin/networkd
COPY --link --from=pkg-apid       /apid                          /rootfs/sbin/apid
COPY --link --from=pkg-authd      /authd                         /rootfs/sbin/authd
COPY --link --from=pkg-powerd     /powerd                        /rootfs/sbin/powerd
COPY --link --from=pkg-workloadd  /workloadd                     /rootfs/sbin/workloadd
COPY --link --from=pkg-timed      /timed                         /rootfs/sbin/timed
COPY --link --from=pkg-consoled   /consoled                      /rootfs/sbin/consoled

COPY --link --from=services       */*.service /rootfs/etc/services/

# ─────────────────────────────────────────────────────────────────────────────
# Compile SELinux policy
# ─────────────────────────────────────────────────────────────────────────────
FROM ${RUST_IMAGE} AS selinux

COPY --link --from=toolchain /secilc /usr/local/bin/secilc

WORKDIR /policy

COPY --link policy/*.cil services/*/*.cil init/*/*.cil ./

RUN secilc -f file_contexts \
  $(find . -name '*.cil' | LC_ALL=c sort)

# ─────────────────────────────────────────────────────────────────────────────
# Create initramfs
# ─────────────────────────────────────────────────────────────────────────────
FROM ${TOOLCHAIN} AS initramfs-builder

COPY --link --from=rootfs-base      /rootfs               /rootfs
COPY --link --from=selinux          /policy/policy.*      /rootfs/etc/selinux/
COPY --link --from=selinux          /policy/file_contexts /file_contexts
COPY --link --from=pkg-millefeuille /init                 /init

RUN ["/mumi", \
  "--dir", "/rootfs", \
  "--file-contexts", "/file_contexts", \
  "--output", "/rootfs.erofs"]

RUN ["/ramune", "create", \
  "--file", "init=/init:755", \
  "--file", "rootfs.erofs=/rootfs.erofs:644", \
  "--output", "/initramfs.img"]

# ─────────────────────────────────────────────────────────────────────────────
# Final installer image
# ─────────────────────────────────────────────────────────────────────────────
FROM scratch

COPY --link --from=initramfs-builder /initramfs.img /initramfs.img

LABEL org.opencontainers.image.title="installer"
LABEL org.opencontainers.image.description="Muak base initramfs"
LABEL org.opencontainers.image.source="https://github.com/muak-os/muak"
