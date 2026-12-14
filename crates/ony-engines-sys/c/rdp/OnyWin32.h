/* SPDX-License-Identifier: GPL-2.0-or-later
 * Ony
 *
 * The few POSIX calls RDPCore.c, RDPProbe.c and RDPTestServer.c make, on Windows, where
 * MSVC has none of them: a mutex, a condition variable, pthread_once, threads that are
 * joined or detached, clock_gettime and usleep. Each is the Win32 call that does the same,
 * so the engine's own files keep mRemoteNXT's code and only include this in place of
 * <pthread.h> and <unistd.h>. Nothing else of pthreads is here: what the files do not use
 * is not offered.
 */

#ifndef ONY_WIN32_H
#define ONY_WIN32_H

#ifdef _WIN32

#include <winsock2.h>
#include <windows.h>
#include <errno.h>
#include <io.h>            // unlink, fileno
#include <limits.h>
#include <process.h>       // _beginthreadex
#include <stdint.h>
#include <stdlib.h>
#include <sys/utime.h>     // _utime, for the diagnostic log's dates
#include <time.h>

// Windows' own MAX_PATH is 260; the diagnostic log's paths are built in buffers of this size.
#ifndef PATH_MAX
#define PATH_MAX 4096
#endif

// MARK: Mutex: a slim reader/writer lock, taken exclusively.

typedef SRWLOCK pthread_mutex_t;
#define PTHREAD_MUTEX_INITIALIZER SRWLOCK_INIT

static inline int pthread_mutex_init(pthread_mutex_t *m, const void *attr) {
    (void)attr;
    InitializeSRWLock(m);
    return 0;
}
static inline int pthread_mutex_destroy(pthread_mutex_t *m) {
    (void)m;   // an SRW lock holds nothing to free
    return 0;
}
static inline int pthread_mutex_lock(pthread_mutex_t *m) {
    AcquireSRWLockExclusive(m);
    return 0;
}
static inline int pthread_mutex_unlock(pthread_mutex_t *m) {
    ReleaseSRWLockExclusive(m);
    return 0;
}

// MARK: Condition variable, waited on with the mutex above.

typedef CONDITION_VARIABLE pthread_cond_t;
#define PTHREAD_COND_INITIALIZER CONDITION_VARIABLE_INIT

static inline int pthread_cond_broadcast(pthread_cond_t *c) {
    WakeAllConditionVariable(c);
    return 0;
}

// MARK: Clocks. CLOCK_MONOTONIC from the performance counter, CLOCK_REALTIME from the C
// library's UTC time, which is what pthread_cond_timedwait's deadline is reckoned in.

typedef int clockid_t;
#define CLOCK_REALTIME 0
#define CLOCK_MONOTONIC 1

static inline int clock_gettime(clockid_t clock, struct timespec *ts) {
    if (clock == CLOCK_MONOTONIC) {
        LARGE_INTEGER frequency, counter;
        QueryPerformanceFrequency(&frequency);
        QueryPerformanceCounter(&counter);
        ts->tv_sec = (time_t)(counter.QuadPart / frequency.QuadPart);
        ts->tv_nsec = (long)((counter.QuadPart % frequency.QuadPart) * 1000000000LL / frequency.QuadPart);
        return 0;
    }
    return timespec_get(ts, TIME_UTC) == TIME_UTC ? 0 : -1;
}

/// Waits until the CLOCK_REALTIME `deadline`, as POSIX's call does: ETIMEDOUT once it passed.
static inline int pthread_cond_timedwait(pthread_cond_t *c, pthread_mutex_t *m, const struct timespec *deadline) {
    struct timespec now;
    clock_gettime(CLOCK_REALTIME, &now);
    long long ms = (long long)(deadline->tv_sec - now.tv_sec) * 1000 + (deadline->tv_nsec - now.tv_nsec) / 1000000;
    if (ms < 0) ms = 0;
    if (ms > 0x7FFFFFFF) ms = 0x7FFFFFFF;
    return SleepConditionVariableSRW(c, m, (DWORD)ms, 0) ? 0 : ETIMEDOUT;
}

// MARK: pthread_once: InitOnceExecuteOnce, which also makes a second caller wait.

typedef INIT_ONCE pthread_once_t;
#define PTHREAD_ONCE_INIT INIT_ONCE_STATIC_INIT

static BOOL CALLBACK ony_once_trampoline(PINIT_ONCE once, PVOID routine, PVOID *context) {
    (void)once;
    (void)context;
    ((void (*)(void))routine)();
    return TRUE;
}
static inline int pthread_once(pthread_once_t *once, void (*routine)(void)) {
    return InitOnceExecuteOnce(once, ony_once_trampoline, (PVOID)routine, NULL) ? 0 : EINVAL;
}

// MARK: Threads: _beginthreadex, so the C runtime is set up in them; the handle is the thread.

typedef HANDLE pthread_t;

struct ony_thread_start {
    void *(*routine)(void *);
    void *argument;
};

static unsigned __stdcall ony_thread_trampoline(void *start) {
    struct ony_thread_start s = *(struct ony_thread_start *)start;
    free(start);
    s.routine(s.argument);
    return 0;
}
static inline int pthread_create(pthread_t *thread, const void *attr, void *(*routine)(void *), void *argument) {
    (void)attr;
    struct ony_thread_start *start = malloc(sizeof *start);
    if (!start) return ENOMEM;
    start->routine = routine;
    start->argument = argument;
    uintptr_t handle = _beginthreadex(NULL, 0, ony_thread_trampoline, start, 0, NULL);
    if (!handle) {
        free(start);
        return EAGAIN;
    }
    *thread = (HANDLE)handle;
    return 0;
}
static inline int pthread_join(pthread_t thread, void **result) {
    if (result) *result = NULL;   // nothing here reads what a thread returned
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
    return 0;
}
static inline int pthread_detach(pthread_t thread) {
    CloseHandle(thread);   // the thread runs on; only the handle to it goes
    return 0;
}

// MARK: strlcpy and strlcat, the BSD C library's (macOS has them, and glibc since 2.38):
// copy or append as much as fits, always end with a NUL, return the length wanted.

#include <string.h>

static inline size_t strlcpy(char *dst, const char *src, size_t size) {
    size_t length = strlen(src);
    if (size > 0) {
        size_t n = length < size - 1 ? length : size - 1;
        memcpy(dst, src, n);
        dst[n] = '\0';
    }
    return length;
}
static inline size_t strlcat(char *dst, const char *src, size_t size) {
    size_t used = strnlen(dst, size);
    if (used == size) return size + strlen(src);   // no NUL in dst: nothing fits
    return used + strlcpy(dst + used, src, size - used);
}

// MARK: usleep, to the millisecond, which is as fine as Windows sleeps.

static inline int usleep(unsigned int microseconds) {
    Sleep((microseconds + 999) / 1000);
    return 0;
}

#endif /* _WIN32 */
#endif /* ONY_WIN32_H */
