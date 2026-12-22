/*
 * A stand-in for LG's libAcbAPI.so.1 (webOS 2 to 4) on a computer. It keeps
 * to what others measured on webOS 3.4 and 4.10 (native/README.md, "webOS 3
 * and 4"): every call is carried out some time after it returns, one that
 * depends on it and comes sooner is lost, and then the plane stays black
 * though all calls returned 1; what is registered outlives the process and
 * is refused the next time. Every call is written to $OLD_TV_LOG, with
 * PICTURE where a film would be seen and BLACK where it would not.
 */
#include <pthread.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

typedef void (*Callback)(long, long, long, long, long, const char *);
enum { UNLOADED, LOADED, PLAYING, PAUSED };
#define TAKES_MS 150

static struct {
    long id, tasks;
    Callback callback;
    char stream[64];
    bool registered, refused, loaded, connected, described, window, late, seen;
    long long busy_until;
} acb;
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;

static long long now_ms(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000LL + t.tv_nsec / 1000000;
}

static void write_down(const char *format, ...) {
    const char *path = getenv("OLD_TV_LOG");
    FILE *f = path ? fopen(path, "a") : NULL;
    if (!f) return;
    va_list args;
    va_start(args, format);
    fprintf(f, "%lld acb ", now_ms());
    vfprintf(f, format, args);
    fputc('\n', f);
    va_end(args);
    fclose(f);
}

/* $OLD_TV_REFUSES: the service answers that call with an error. */
static bool refuses(const char *name) {
    const char *what = getenv("OLD_TV_REFUSES");
    return what && !strcmp(what, name);
}

/* The file that stands for the service's own memory. */
static const char *registry(void) { return getenv("OLD_TV_REGISTRY"); }

typedef struct { long id, task, play; Callback callback; char reply[200]; } Answer;

static void *answer_thread(void *p) {
    Answer *a = p;
    usleep(TAKES_MS * 1000 * 2 / 3);
    a->callback(a->id, a->task, 1, 1, a->play, a->reply);
    free(a);
    return NULL;
}

/* A call the service carries out in its own time; `after` needs the one
 * before to be done. */
static int task(long *out, bool after, long play, const char *name) {
    long long now = now_ms();
    if (after && now < acb.busy_until) {
        acb.late = true;
        write_down("%s came %lld ms too soon: piplineID key Error!!", name, acb.busy_until - now);
    } else {
        write_down("%s", name);
    }
    acb.busy_until = now + TAKES_MS;
    if (out) *out = ++acb.tasks;
    if (acb.callback) {
        Answer *a = calloc(1, sizeof *a);
        a->id = acb.id, a->task = acb.tasks, a->play = play, a->callback = acb.callback;
        snprintf(a->reply, sizeof a->reply, "%s", acb.refused
            ? "{\"returnValue\":false,\"errorText\":\"ACB object was already registered or sinkType(0) or purpose(1) is not valid\"}"
            : refuses(name) ? "{\"returnValue\":false,\"errorCode\":\"ERROR_06\",\"errorText\":\"Invalid argument\",\"context\":\"\"}"
            : "{\"returnValue\":true,\"context\":\"_x\",\"sinkType\":\"main\"}");
        pthread_t t;
        if (pthread_create(&t, NULL, answer_thread, a) == 0) pthread_detach(t);
        else free(a);
    }
    return 1;
}

static void look(bool on) {
    bool seen = on && !acb.refused && !acb.late && acb.loaded && acb.connected && acb.described && acb.window;
    if (seen != acb.seen || (on && !seen))
        write_down(seen ? "PICTURE" : on ? "BLACK refused=%d late=%d loaded=%d connected=%d described=%d window=%d" : "NO PICTURE",
                   acb.refused, acb.late, acb.loaded, acb.connected, acb.described, acb.window);
    acb.seen = seen;
}

long AcbAPI_create(void) {
    pthread_mutex_lock(&lock);
    long tasks = acb.tasks;
    long id = acb.id + 1;
    memset(&acb, 0, sizeof acb);
    acb.id = id, acb.tasks = tasks;
    write_down("create %ld", id);
    pthread_mutex_unlock(&lock);
    return id;
}

bool AcbAPI_initialize(long id, int type, const char *app, Callback callback) {
    pthread_mutex_lock(&lock);
    acb.callback = callback;
    acb.refused = registry() && access(registry(), F_OK) == 0;
    acb.registered = true;
    if (registry()) fclose(fopen(registry(), "w"));
    write_down("initialize %ld type=%d app=%s%s", id, type, app, acb.refused ? " (left by another run)" : "");
    pthread_mutex_unlock(&lock);
    return true;
}

bool AcbAPI_setSinkType(long id, int sink) {
    (void)id;
    write_down("sink %d", sink);
    return sink == 0;
}

bool AcbAPI_setMediaId(long id, const char *stream) {
    (void)id;
    pthread_mutex_lock(&lock);
    snprintf(acb.stream, sizeof acb.stream, "%s", stream);
    acb.loaded = acb.connected = acb.described = acb.window = acb.late = false;
    task(NULL, false, 0, "stream");
    pthread_mutex_unlock(&lock);
    return true;
}

int AcbAPI_setState(long id, int app, int play, long *out) {
    static const char *names[] = { "unloaded", "loaded", "playing", "paused" };
    (void)id;
    pthread_mutex_lock(&lock);
    int r = task(out, play == LOADED, play, app == 1 && play >= 0 && play <= 3 ? names[play] : "state?");
    if (play == LOADED) acb.loaded = acb.stream[0] != 0;
    look(play == PLAYING || play == PAUSED);
    pthread_mutex_unlock(&lock);
    return r;
}

int AcbAPI_connectDass(long id, int sink, long *out) {
    (void)id;
    pthread_mutex_lock(&lock);
    int r = task(out, true, 1, "connect");
    acb.connected = acb.loaded && sink == 0;
    pthread_mutex_unlock(&lock);
    return r;
}

int AcbAPI_setMediaVideoData(long id, const char *json, long *out) {
    (void)id;
    static const char *needed[] = { "\"content\":\"movie\"", "\"adaptive\":", "\"bitRate\":", "\"data3D\":", "\"frameRate\":",
        "\"hdrType\":", "\"height\":", "\"width\":", "\"mediaSei\":", "\"mediaVui\":", "\"hfr\":", "\"path\":\"network\"",
        "\"pixelAspectRatio\":", "\"rotation\":", "\"scanType\":\"VIDEO_", "\"specificRendering\":" };
    char context[80];
    pthread_mutex_lock(&lock);
    int r = task(out, true, 1, "picture data");
    snprintf(context, sizeof context, "\"context\":\"%s\"", acb.stream);
    acb.described = strstr(json, context) != NULL && !refuses("picture data");
    for (unsigned i = 0; i < sizeof needed / sizeof *needed; i++) {
        if (!strstr(json, needed[i])) {
            acb.described = false;
            write_down("ERROR_06 Invalid argument: no %s", needed[i]);
        }
    }
    pthread_mutex_unlock(&lock);
    return r;
}

int AcbAPI_setMediaAudioData(long id, const char *json, long *out) {
    (void)id;
    (void)json;
    if (out) *out = ++acb.tasks;
    write_down("sound data");
    return 1;
}

int AcbAPI_setDisplayWindow(long id, long x, long y, long w, long h, bool full, long *out) {
    char line[80];
    (void)id;
    snprintf(line, sizeof line, "window %ld,%ld %ldx%ld full=%d", x, y, w, h, full);
    pthread_mutex_lock(&lock);
    /* A window larger than the screen turns the plane off. */
    acb.window = x == 0 && y == 0 && w <= 1920 && h <= 1080;
    int r = task(out, false, 1, line);
    pthread_mutex_unlock(&lock);
    return r;
}

int AcbAPI_finalize(long id) {
    /* No lock: a crash calls this from its handler. */
    acb.callback = NULL;
    look(false);
    if (acb.registered && registry()) unlink(registry());
    acb.registered = false;
    write_down("finalize %ld", id);
    return 1;
}

void AcbAPI_destroy(long id) { write_down("destroy %ld", id); }
