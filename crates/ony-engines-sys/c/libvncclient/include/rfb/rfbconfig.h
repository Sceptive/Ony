/*
 * mRemoteNXT: written by hand from include/rfb/rfbconfig.h.cmakein for the client part of
 * LibVNCServer 0.9.15 kept in this folder (tag LibVNCServer-0.9.15 of
 * https://github.com/LibVNC/libvncserver, archive sha256
 * 62352c7795e231dfce044beb96156065a05a05c974e5de9e023d688d8ff675d7), in place of the file
 * CMake would generate. Every other file here is upstream's, unchanged but for two changes,
 * each marked "mRemoteNXT:" where it is made: src/libvncclient/tls_openssl.c checks a server
 * reached by IP address against the IP addresses in its certificate, and
 * src/libvncclient/rfbclient.c works out the MS-Logon II Diffie-Hellman with 64-bit integers,
 * since OpenSSL 3 refuses a modulus that small.
 *
 * Ony: copied from mRemoteNXT (commit c0925dd), and this file split by operating system:
 * mRemoteNXT's values are macOS's; Linux differs in <endian.h>, and Windows (MSVC) has
 * Winsock and Win32 threads in place of the POSIX headers. Changes to upstream's own files
 * made by Ony are marked "Ony:" where they are made.
 */
#ifndef _RFB_RFBCONFIG_H
#define _RFB_RFBCONFIG_H 1

/* rfb/rfbconfig.h. Generated automatically by cmake. */

/* Enable 24 bit per pixel in native framebuffer */
#define LIBVNCSERVER_ALLOW24BPP 1

/* What every system has. */
#define LIBVNCSERVER_HAVE_FTIME 1
#define LIBVNCSERVER_HAVE_GETHOSTBYNAME 1
#define LIBVNCSERVER_HAVE_GETHOSTNAME 1
#define LIBVNCSERVER_HAVE_INET_NTOA 1
#define LIBVNCSERVER_HAVE_MEMMOVE 1
#define LIBVNCSERVER_HAVE_MEMSET 1
#define LIBVNCSERVER_HAVE_SELECT 1
#define LIBVNCSERVER_HAVE_SOCKET 1
#define LIBVNCSERVER_HAVE_STRCHR 1
#define LIBVNCSERVER_HAVE_STRCSPN 1
#define LIBVNCSERVER_HAVE_STRDUP 1
#define LIBVNCSERVER_HAVE_STRERROR 1
#define LIBVNCSERVER_HAVE_STRSTR 1
#define LIBVNCSERVER_HAVE_SYS_STAT_H 1
#define LIBVNCSERVER_HAVE_SYS_TYPES_H 1
#define LIBVNCSERVER_HAVE_VPRINTF 1

/* The libraries linked with it: libjpeg (Tight), zlib, OpenSSL. */
#define LIBVNCSERVER_HAVE_LIBJPEG 1
#define LIBVNCSERVER_HAVE_LIBZ 1
#define LIBVNCSERVER_HAVE_LIBSSL 1
/* #undef LIBVNCSERVER_HAVE_LIBPNG */
/* #undef LIBVNCSERVER_HAVE_LZO */
/* #undef LIBVNCSERVER_HAVE_LIBGCRYPT */
/* #undef LIBVNCSERVER_HAVE_GNUTLS */
/* #undef LIBVNCSERVER_HAVE_SASL */
/* #undef LIBVNCSERVER_WITH_WEBSOCKETS */

/* Enable IPv6 support */
#define LIBVNCSERVER_IPv6 1

#if defined(_WIN32)
/* Ony: Windows (MSVC): Winsock, Win32 threads, none of the POSIX headers. Upstream's own
 * test is WIN32, which rfbproto.h makes before it includes this file: the build defines it
 * (crates/ony-engines-sys/build.rs). */
#define LIBVNCSERVER_HAVE_WS2TCPIP_H 1
#define LIBVNCSERVER_HAVE_WIN32THREADS 1
#define LIBVNCSERVER_HAVE_FCNTL_H 1
#else
/* macOS (mRemoteNXT's values) and Linux. */
#define LIBVNCSERVER_HAVE_DIRENT_H 1
#define LIBVNCSERVER_HAVE_FCNTL_H 1
#define LIBVNCSERVER_HAVE_GETTIMEOFDAY 1
#define LIBVNCSERVER_HAVE_MKFIFO 1
#define LIBVNCSERVER_HAVE_LIBPTHREAD 1
#define LIBVNCSERVER_HAVE_NETINET_IN_H 1
#define LIBVNCSERVER_HAVE_SYS_SOCKET_H 1
#define LIBVNCSERVER_HAVE_SYS_TIME_H 1
#define LIBVNCSERVER_HAVE_SYS_WAIT_H 1
#define LIBVNCSERVER_HAVE_SYS_UIO_H 1
#define LIBVNCSERVER_HAVE_SYS_RESOURCE_H 1
#define LIBVNCSERVER_HAVE_UNISTD_H 1
#define LIBVNCSERVER_HAVE_VFORK 1
#define LIBVNCSERVER_HAVE_WORKING_FORK 1
#define LIBVNCSERVER_HAVE_WORKING_VFORK 1
#define LIBVNCSERVER_HAVE_MMAP 1
#define LIBVNCSERVER_HAVE_FORK 1
#if defined(__linux__)
/* Ony: glibc and musl have <endian.h>; macOS has neither it nor <sys/endian.h>. */
#define LIBVNCSERVER_HAVE_ENDIAN_H 1
#endif
#endif

/* Need a typedef for in_addr_t */
/* #undef LIBVNCSERVER_NEED_INADDR_T */

/* Define to the full name and version of this package. */
#define LIBVNCSERVER_PACKAGE_STRING  "LibVNCServer 0.9.15"

/* Define to the version of this package. */
#define LIBVNCSERVER_PACKAGE_VERSION  "0.9.15"
#define LIBVNCSERVER_VERSION "0.9.15"
#define LIBVNCSERVER_VERSION_MAJOR "0"
#define LIBVNCSERVER_VERSION_MINOR "9"
#define LIBVNCSERVER_VERSION_PATCHLEVEL "15"

/* Every system Ony builds for is little-endian. */
/* #undef LIBVNCSERVER_WORDS_BIGENDIAN */

/* Define to `int' if <sys/types.h> does not define. */
#if !defined(_WIN32)
#define HAVE_LIBVNCSERVER_PID_T 1
#endif
#ifndef HAVE_LIBVNCSERVER_PID_T
typedef int pid_t;
#endif

/* The type for size_t */
#define HAVE_LIBVNCSERVER_SIZE_T 1
#ifndef HAVE_LIBVNCSERVER_SIZE_T
typedef int size_t;
#endif

/* The type for socklen */
#define HAVE_LIBVNCSERVER_SOCKLEN_T 1
#ifndef HAVE_LIBVNCSERVER_SOCKLEN_T
typedef int socklen_t;
#endif

/* once: _RFB_RFBCONFIG_H */
#endif
