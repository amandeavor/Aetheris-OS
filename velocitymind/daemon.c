// SPDX-License-Identifier: GPL-3.0-or-later
// File: velocitymind/daemon.c
#define _GNU_SOURCE
#include <ctype.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <sqlite3.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/fanotify.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/types.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

#define DEFAULT_DB_DIR "/var/lib/velocitymind"
#define DEFAULT_DB_PATH "/var/lib/velocitymind/history.db"
#define DEFAULT_SOCKET_DIR "/run/velocitymind"
#define DEFAULT_SOCKET_PATH "/run/velocitymind/velocitymind.sock"

static volatile sig_atomic_t g_running = 1;
static int g_server_fd = -1;
static char g_socket_path[sizeof(((struct sockaddr_un *)0)->sun_path)] = DEFAULT_SOCKET_PATH;

static sqlite3 *db = NULL;
static char prev_app[256] = "";
static char current_app[256] = "";
static pthread_mutex_t state_mutex = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t db_mutex = PTHREAD_MUTEX_INITIALIZER;

static sqlite3_stmt *stmt_insert_v1 = NULL;
static sqlite3_stmt *stmt_insert_v2 = NULL;
static sqlite3_stmt *stmt_query_v1 = NULL;
static sqlite3_stmt *stmt_query_v2 = NULL;
static sqlite3_stmt *stmt_upsert_app = NULL;
static sqlite3_stmt *stmt_upsert_lib = NULL;
static sqlite3_stmt *stmt_query_libs = NULL;

static void handle_signal(int sig) {
    (void)sig;
    g_running = 0;
}

static void copy_str(char *dst, size_t dst_sz, const char *src) {
    if (dst_sz == 0) return;
    if (!src) {
        dst[0] = '\0';
        return;
    }
    size_t len = strnlen(src, dst_sz - 1);
    memcpy(dst, src, len);
    dst[len] = '\0';
}

static int is_safe_app_name(const char *name) {
    if (!name || name[0] == '\0') return 0;
    for (const char *p = name; *p; ++p) {
        unsigned char c = (unsigned char)*p;
        if (!(isalnum(c) || c == '-' || c == '_' || c == '.')) {
            return 0;
        }
    }
    return strcmp(name, ".") != 0 && strcmp(name, "..") != 0;
}

static int get_current_temporal_bin(void) {
    time_t raw_time = time(NULL);
    struct tm time_info;
    if (!localtime_r(&raw_time, &time_info)) {
        return 0;
    }
    int hour = time_info.tm_hour;
    if (hour >= 6 && hour < 12) return 0;
    if (hour >= 12 && hour < 18) return 1;
    if (hour >= 18 && hour < 24) return 2;
    return 3;
}

static void trigger_cache_prefetch(const char *binary_path) {
    if (!binary_path || binary_path[0] != '/') return;

    int fd = open(binary_path, O_RDONLY | O_NONBLOCK | O_NOFOLLOW | O_CLOEXEC);
    if (fd < 0) return;

    struct stat file_info;
    if (fstat(fd, &file_info) == 0 && S_ISREG(file_info.st_mode) && file_info.st_size > 0) {
        (void)posix_fadvise(fd, 0, file_info.st_size, POSIX_FADV_WILLNEED);
    }
    close(fd);
}

static int resolve_app_binary(const char *app_name, char *out, size_t out_sz) {
    if (!is_safe_app_name(app_name) || out_sz == 0) return 0;

    static const char *search_dirs[] = { "/usr/bin", "/usr/local/bin", "/bin", NULL };
    for (int i = 0; search_dirs[i] != NULL; ++i) {
        char candidate[PATH_MAX];
        int n = snprintf(candidate, sizeof(candidate), "%s/%s", search_dirs[i], app_name);
        if (n <= 0 || (size_t)n >= sizeof(candidate)) continue;

        struct stat st;
        if (stat(candidate, &st) == 0 && S_ISREG(st.st_mode) && (st.st_mode & (S_IXUSR | S_IXGRP | S_IXOTH))) {
            copy_str(out, out_sz, candidate);
            return 1;
        }
    }
    return 0;
}

static int prepare_stmt(const char *sql, sqlite3_stmt **out) {
    int rc = sqlite3_prepare_v2(db, sql, -1, out, NULL);
    if (rc != SQLITE_OK) {
        fprintf(stderr, "VelocityMind: prepare failed (%s): %s\n", sqlite3_errmsg(db), sql);
        return -1;
    }
    return 0;
}

static int initialize_database(const char *db_path) {
    if (mkdir(DEFAULT_DB_DIR, 0750) != 0 && errno != EEXIST) {
        fprintf(stderr, "VelocityMind: warning creating %s: %s\n", DEFAULT_DB_DIR, strerror(errno));
    }

    int rc = sqlite3_open(db_path, &db);
    if (rc != SQLITE_OK) {
        fprintf(stderr, "VelocityMind: failed to open DB %s: %s\n", db_path, db ? sqlite3_errmsg(db) : "oom");
        return -1;
    }

    sqlite3_busy_timeout(db, 2000);

    const char *sql_create =
        "CREATE TABLE IF NOT EXISTS transitions ("
        "  from_app TEXT NOT NULL,"
        "  to_app TEXT NOT NULL,"
        "  time_bin INTEGER NOT NULL,"
        "  transition_count INTEGER NOT NULL DEFAULT 1,"
        "  PRIMARY KEY (from_app, to_app, time_bin)"
        ");"
        "CREATE TABLE IF NOT EXISTS transitions_v2 ("
        "  from_app_2 TEXT NOT NULL,"
        "  from_app_1 TEXT NOT NULL,"
        "  to_app TEXT NOT NULL,"
        "  time_bin INTEGER NOT NULL,"
        "  transition_count INTEGER NOT NULL DEFAULT 1,"
        "  PRIMARY KEY (from_app_2, from_app_1, to_app, time_bin)"
        ");"
        "CREATE TABLE IF NOT EXISTS applications ("
        "  app_name TEXT PRIMARY KEY,"
        "  binary_path TEXT NOT NULL"
        ");"
        "CREATE TABLE IF NOT EXISTS app_libraries ("
        "  app_name TEXT NOT NULL,"
        "  library_path TEXT NOT NULL,"
        "  hit_count INTEGER NOT NULL DEFAULT 1,"
        "  PRIMARY KEY (app_name, library_path)"
        ");";

    char *errmsg = NULL;
    rc = sqlite3_exec(db, sql_create, NULL, NULL, &errmsg);
    if (rc != SQLITE_OK) {
        fprintf(stderr, "VelocityMind: schema init failed: %s\n", errmsg ? errmsg : "unknown");
        sqlite3_free(errmsg);
        return -1;
    }

    if (prepare_stmt(
            "INSERT INTO transitions (from_app, to_app, time_bin, transition_count) "
            "VALUES (?, ?, ?, 1) "
            "ON CONFLICT(from_app, to_app, time_bin) DO UPDATE SET transition_count = transition_count + 1;",
            &stmt_insert_v1) != 0 ||
        prepare_stmt(
            "INSERT INTO transitions_v2 (from_app_2, from_app_1, to_app, time_bin, transition_count) "
            "VALUES (?, ?, ?, ?, 1) "
            "ON CONFLICT(from_app_2, from_app_1, to_app, time_bin) DO UPDATE SET transition_count = transition_count + 1;",
            &stmt_insert_v2) != 0 ||
        prepare_stmt(
            "SELECT to_app, binary_path FROM transitions "
            "JOIN applications ON transitions.to_app = applications.app_name "
            "WHERE from_app = ? AND time_bin = ? ORDER BY transition_count DESC LIMIT 1;",
            &stmt_query_v1) != 0 ||
        prepare_stmt(
            "SELECT to_app, binary_path FROM transitions_v2 "
            "JOIN applications ON transitions_v2.to_app = applications.app_name "
            "WHERE from_app_2 = ? AND from_app_1 = ? AND time_bin = ? ORDER BY transition_count DESC LIMIT 1;",
            &stmt_query_v2) != 0 ||
        prepare_stmt(
            "INSERT INTO applications (app_name, binary_path) VALUES (?, ?) "
            "ON CONFLICT(app_name) DO UPDATE SET binary_path = excluded.binary_path;",
            &stmt_upsert_app) != 0 ||
        prepare_stmt(
            "INSERT INTO app_libraries (app_name, library_path, hit_count) VALUES (?, ?, 1) "
            "ON CONFLICT(app_name, library_path) DO UPDATE SET hit_count = hit_count + 1;",
            &stmt_upsert_lib) != 0 ||
        prepare_stmt(
            "SELECT library_path FROM app_libraries WHERE app_name = ? ORDER BY hit_count DESC LIMIT 5;",
            &stmt_query_libs) != 0) {
        return -1;
    }

    return 0;
}

static void finalize_statements(void) {
    if (stmt_insert_v1) sqlite3_finalize(stmt_insert_v1);
    if (stmt_insert_v2) sqlite3_finalize(stmt_insert_v2);
    if (stmt_query_v1) sqlite3_finalize(stmt_query_v1);
    if (stmt_query_v2) sqlite3_finalize(stmt_query_v2);
    if (stmt_upsert_app) sqlite3_finalize(stmt_upsert_app);
    if (stmt_upsert_lib) sqlite3_finalize(stmt_upsert_lib);
    if (stmt_query_libs) sqlite3_finalize(stmt_query_libs);
}

static void register_application_binary(const char *app_name) {
    char bin_path[PATH_MAX];
    if (!resolve_app_binary(app_name, bin_path, sizeof(bin_path))) {
        return;
    }
    sqlite3_reset(stmt_upsert_app);
    sqlite3_bind_text(stmt_upsert_app, 1, app_name, -1, SQLITE_TRANSIENT);
    sqlite3_bind_text(stmt_upsert_app, 2, bin_path, -1, SQLITE_TRANSIENT);
    (void)sqlite3_step(stmt_upsert_app);
}

static void log_library_access(const char *app, const char *library_path) {
    pthread_mutex_lock(&db_mutex);
    if (stmt_upsert_lib) {
        sqlite3_reset(stmt_upsert_lib);
        sqlite3_bind_text(stmt_upsert_lib, 1, app, -1, SQLITE_TRANSIENT);
        sqlite3_bind_text(stmt_upsert_lib, 2, library_path, -1, SQLITE_TRANSIENT);
        (void)sqlite3_step(stmt_upsert_lib);
    }
    pthread_mutex_unlock(&db_mutex);
}

static void *library_monitor_thread(void *arg) {
    (void)arg;

    int fan_fd = fanotify_init(FAN_CLASS_NOTIF | FAN_CLOEXEC, O_RDONLY | O_LARGEFILE | O_CLOEXEC);
    if (fan_fd < 0) {
        fprintf(stderr, "VelocityMind: fanotify_init disabled: %s\n", strerror(errno));
        return NULL;
    }

    if (fanotify_mark(fan_fd, FAN_MARK_ADD, FAN_OPEN | FAN_EVENT_ON_CHILD, AT_FDCWD, "/usr/lib") < 0) {
        fprintf(stderr, "VelocityMind: fanotify_mark failed: %s\n", strerror(errno));
        close(fan_fd);
        return NULL;
    }

    struct fanotify_event_metadata buf[64];
    struct pollfd pfd = { .fd = fan_fd, .events = POLLIN };
    while (g_running) {
        int prc = poll(&pfd, 1, 500);
        if (prc < 0) {
            if (errno == EINTR) continue;
            fprintf(stderr, "VelocityMind: fanotify poll error: %s\n", strerror(errno));
            break;
        }
        if (prc == 0) continue;

        ssize_t len = read(fan_fd, buf, sizeof(buf));
        if (len < 0) {
            if (errno == EINTR || errno == EAGAIN) continue;
            fprintf(stderr, "VelocityMind: fanotify read error: %s\n", strerror(errno));
            break;
        }
        if (len == 0) break;

        const struct fanotify_event_metadata *metadata = buf;
        while (FAN_EVENT_OK(metadata, len)) {
            if (metadata->vers != FANOTIFY_METADATA_VERSION) {
                if (metadata->fd >= 0) close(metadata->fd);
                fprintf(stderr, "VelocityMind: fanotify metadata version mismatch\n");
                close(fan_fd);
                return NULL;
            }
            if (metadata->fd >= 0) {
                char fd_path[64];
                char file_path[PATH_MAX];
                int n = snprintf(fd_path, sizeof(fd_path), "/proc/self/fd/%d", metadata->fd);
                if (n > 0 && (size_t)n < sizeof(fd_path)) {
                    ssize_t path_len = readlink(fd_path, file_path, sizeof(file_path) - 1);
                    if (path_len > 0) {
                        file_path[path_len] = '\0';
                        if (strstr(file_path, ".so") != NULL) {
                            char comm_path[64];
                            char comm[64];
                            int cn = snprintf(comm_path, sizeof(comm_path), "/proc/%d/comm", (int)metadata->pid);
                            if (cn > 0 && (size_t)cn < sizeof(comm_path)) {
                                int comm_fd = open(comm_path, O_RDONLY | O_CLOEXEC);
                                if (comm_fd >= 0) {
                                    ssize_t comm_len = read(comm_fd, comm, sizeof(comm) - 1);
                                    close(comm_fd);
                                    if (comm_len > 0) {
                                        comm[comm_len] = '\0';
                                        char *nl = strchr(comm, '\n');
                                        if (nl) *nl = '\0';

                                        char active_app[256];
                                        pthread_mutex_lock(&state_mutex);
                                        copy_str(active_app, sizeof(active_app), current_app);
                                        pthread_mutex_unlock(&state_mutex);

                                        if (active_app[0] != '\0' && strncmp(comm, active_app, 15) == 0) {
                                            log_library_access(active_app, file_path);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                close(metadata->fd);
            }
            metadata = FAN_EVENT_NEXT(metadata, len);
        }
    }

    close(fan_fd);
    return NULL;
}

static void predict_and_prefetch(const char *p2, const char *p1, int time_bin) {
    char predicted_app[256] = "";
    char binary_path[PATH_MAX] = "";
    char libs[5][PATH_MAX];
    int lib_count = 0;
    int found = 0;

    pthread_mutex_lock(&db_mutex);

    if (p2[0] != '\0' && p1[0] != '\0' && stmt_query_v2) {
        sqlite3_reset(stmt_query_v2);
        sqlite3_bind_text(stmt_query_v2, 1, p2, -1, SQLITE_TRANSIENT);
        sqlite3_bind_text(stmt_query_v2, 2, p1, -1, SQLITE_TRANSIENT);
        sqlite3_bind_int(stmt_query_v2, 3, time_bin);

        if (sqlite3_step(stmt_query_v2) == SQLITE_ROW) {
            const unsigned char *app_col = sqlite3_column_text(stmt_query_v2, 0);
            const unsigned char *bin_col = sqlite3_column_text(stmt_query_v2, 1);
            if (app_col && bin_col) {
                copy_str(predicted_app, sizeof(predicted_app), (const char *)app_col);
                copy_str(binary_path, sizeof(binary_path), (const char *)bin_col);
                found = 1;
            }
        }
    }

    if (!found && p1[0] != '\0' && stmt_query_v1) {
        sqlite3_reset(stmt_query_v1);
        sqlite3_bind_text(stmt_query_v1, 1, p1, -1, SQLITE_TRANSIENT);
        sqlite3_bind_int(stmt_query_v1, 2, time_bin);

        if (sqlite3_step(stmt_query_v1) == SQLITE_ROW) {
            const unsigned char *app_col = sqlite3_column_text(stmt_query_v1, 0);
            const unsigned char *bin_col = sqlite3_column_text(stmt_query_v1, 1);
            if (app_col && bin_col) {
                copy_str(predicted_app, sizeof(predicted_app), (const char *)app_col);
                copy_str(binary_path, sizeof(binary_path), (const char *)bin_col);
                found = 1;
            }
        }
    }

    if (found && stmt_query_libs) {
        sqlite3_reset(stmt_query_libs);
        sqlite3_bind_text(stmt_query_libs, 1, predicted_app, -1, SQLITE_TRANSIENT);
        while (lib_count < 5 && sqlite3_step(stmt_query_libs) == SQLITE_ROW) {
            const unsigned char *lib_col = sqlite3_column_text(stmt_query_libs, 0);
            if (lib_col) {
                copy_str(libs[lib_count], sizeof(libs[lib_count]), (const char *)lib_col);
                lib_count++;
            }
        }
    }

    pthread_mutex_unlock(&db_mutex);

    if (found) {
        trigger_cache_prefetch(binary_path);
        for (int i = 0; i < lib_count; ++i) {
            trigger_cache_prefetch(libs[i]);
        }
    }
}

static void log_transition(const char *new_app) {
    int active_bin = get_current_temporal_bin();
    char local_prev[256];
    char local_curr[256];
    int changed = 0;

    pthread_mutex_lock(&state_mutex);
    if (strcmp(current_app, new_app) == 0) {
        pthread_mutex_unlock(&state_mutex);
        return;
    }
    copy_str(local_prev, sizeof(local_prev), prev_app);
    copy_str(local_curr, sizeof(local_curr), current_app);
    changed = (local_curr[0] != '\0');
    copy_str(prev_app, sizeof(prev_app), current_app);
    copy_str(current_app, sizeof(current_app), new_app);
    pthread_mutex_unlock(&state_mutex);

    pthread_mutex_lock(&db_mutex);
    register_application_binary(new_app);
    if (changed) {
        if (local_prev[0] != '\0' && stmt_insert_v2) {
            sqlite3_reset(stmt_insert_v2);
            sqlite3_bind_text(stmt_insert_v2, 1, local_prev, -1, SQLITE_TRANSIENT);
            sqlite3_bind_text(stmt_insert_v2, 2, local_curr, -1, SQLITE_TRANSIENT);
            sqlite3_bind_text(stmt_insert_v2, 3, new_app, -1, SQLITE_TRANSIENT);
            sqlite3_bind_int(stmt_insert_v2, 4, active_bin);
            (void)sqlite3_step(stmt_insert_v2);
        }
        if (stmt_insert_v1) {
            sqlite3_reset(stmt_insert_v1);
            sqlite3_bind_text(stmt_insert_v1, 1, local_curr, -1, SQLITE_TRANSIENT);
            sqlite3_bind_text(stmt_insert_v1, 2, new_app, -1, SQLITE_TRANSIENT);
            sqlite3_bind_int(stmt_insert_v1, 3, active_bin);
            (void)sqlite3_step(stmt_insert_v1);
        }
    }
    pthread_mutex_unlock(&db_mutex);

    predict_and_prefetch(local_curr, new_app, active_bin);
}

static int run_socket_listener(void) {
    struct sockaddr_un addr;
    char buffer[256];

    if (strcmp(g_socket_path, DEFAULT_SOCKET_PATH) == 0) {
        if (mkdir(DEFAULT_SOCKET_DIR, 0755) != 0 && errno != EEXIST) {
            perror("Failed to create socket directory");
            return -1;
        }
    }

    g_server_fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (g_server_fd < 0) {
        perror("Failed to create socket");
        return -1;
    }

    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    copy_str(addr.sun_path, sizeof(addr.sun_path), g_socket_path);
    unlink(g_socket_path);

    mode_t old_umask = umask(0117);
    int bind_rc = bind(g_server_fd, (struct sockaddr *)&addr, sizeof(addr));
    umask(old_umask);
    if (bind_rc < 0) {
        perror("Failed to bind socket");
        close(g_server_fd);
        g_server_fd = -1;
        return -1;
    }

    if (listen(g_server_fd, 8) < 0) {
        perror("Failed to listen on socket");
        close(g_server_fd);
        g_server_fd = -1;
        unlink(g_socket_path);
        return -1;
    }

    printf("VelocityMind listening on socket: %s\n", g_socket_path);
    fflush(stdout);

    while (g_running) {
        int client_fd = accept4(g_server_fd, NULL, NULL, SOCK_CLOEXEC);
        if (client_fd < 0) {
            if (errno == EINTR) continue;
            break;
        }

        struct timeval timeout = { .tv_sec = 1, .tv_usec = 0 };
        (void)setsockopt(client_fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout));

        size_t total = 0;
        while (total < sizeof(buffer) - 1) {
            ssize_t n = read(client_fd, buffer + total, sizeof(buffer) - 1 - total);
            if (n <= 0) break;
            total += (size_t)n;
            if (memchr(buffer, '\n', total) != NULL) break;
        }
        buffer[total] = '\0';
        close(client_fd);

        char *trimmed = buffer;
        while (*trimmed && isspace((unsigned char)*trimmed)) trimmed++;
        size_t len = strlen(trimmed);
        while (len > 0 && isspace((unsigned char)trimmed[len - 1])) {
            trimmed[--len] = '\0';
        }

        if (len > 0 && len < 256 && is_safe_app_name(trimmed)) {
            log_transition(trimmed);
        }
    }

    close(g_server_fd);
    g_server_fd = -1;
    unlink(g_socket_path);
    return 0;
}

int main(void) {
    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_handler = handle_signal;
    sigaction(SIGINT, &sa, NULL);
    sigaction(SIGTERM, &sa, NULL);

    const char *env_db = getenv("VELOCITYMIND_DB");
    const char *db_path = (env_db && env_db[0] != '\0') ? env_db : DEFAULT_DB_PATH;

    const char *env_sock = getenv("VELOCITYMIND_SOCKET");
    if (env_sock && env_sock[0] != '\0') {
        copy_str(g_socket_path, sizeof(g_socket_path), env_sock);
    }

    if (initialize_database(db_path) != 0) {
        finalize_statements();
        if (db) sqlite3_close(db);
        return 1;
    }

    pthread_t monitor_tid;
    int thread_ok = (pthread_create(&monitor_tid, NULL, library_monitor_thread, NULL) == 0);

    int rc = run_socket_listener();

    g_running = 0;
    if (thread_ok) {
        pthread_join(monitor_tid, NULL);
    }

    finalize_statements();
    sqlite3_close(db);
    return (rc == 0) ? 0 : 1;
}
