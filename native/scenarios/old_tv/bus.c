/*
 * A stand-in for webOS's libluna-service2.so.3 on a computer: the few calls
 * src/luna.rs makes, and behind them a made-up media server that behaves as
 * others measured com.webos.media on webOS 4.10 (native/README.md, "webOS 3
 * and 4"). It plays nothing: time runs, and every call is written to
 * $OLD_TV_LOG for scenarios/old_tv.py.
 *
 * $OLD_TV_WANTS says how a stream has to be asked for:
 *   plain   without mediaTransportType; with it the server names the stream
 *           and never fetches it, without a word (the default);
 *   typed   with it; without it the load is refused;
 *   never   it never fetches anything.
 */
#include <glib.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct { int code; char *message; const char *file; int line; const char *func; void *pad; unsigned long magic; } LSError;
typedef struct { char *payload; } LSMessage;
typedef struct { GMainContext *context; } LSHandle;
typedef bool (*Filter)(LSHandle *, LSMessage *, void *);

typedef struct {
    int number;
    bool fetched, loaded, playing, wants_play;
    gint64 position; /* ms */
    Filter filter;   /* the subscription */
    void *data;
    unsigned long token;
} Stream;

#define LENGTH_MS 634000
#define MOST 64
static Stream streams[MOST];
static int count;
static unsigned long tokens;
static LSHandle handle;

static void write_down(const char *format, ...) {
    const char *path = getenv("OLD_TV_LOG");
    FILE *f = path ? fopen(path, "a") : NULL;
    if (!f) return;
    va_list args;
    va_start(args, format);
    fprintf(f, "%lld bus ", (long long)(g_get_monotonic_time() / 1000));
    vfprintf(f, format, args);
    fputc('\n', f);
    va_end(args);
    fclose(f);
}

/* ---- Answers, after a while, on the loop's thread ---- */

typedef struct { Filter filter; void *data; char *payload; Stream *stream; unsigned long token; void (*then)(Stream *); } Later;

static gboolean deliver(gpointer p) {
    Later *l = p;
    /* A cancelled subscription is told nothing more. */
    if (l->filter && (!l->stream || l->stream->token == l->token)) {
        LSMessage m = { l->payload };
        l->filter(&handle, &m, l->data);
    }
    if (l->then) l->then(l->stream);
    g_free(l->payload);
    g_free(l);
    return G_SOURCE_REMOVE;
}

static void later(guint ms, Later l) {
    GSource *s = g_timeout_source_new(ms);
    g_source_set_callback(s, deliver, g_memdup2(&l, sizeof l), NULL);
    g_source_attach(s, handle.context);
    g_source_unref(s);
}

static void answer(guint ms, Filter f, void *data, char *payload) {
    later(ms, (Later){ .filter = f, .data = data, .payload = payload });
}

static void event(Stream *s, guint ms, char *payload, void (*then)(Stream *)) {
    later(ms, (Later){ .filter = s->filter, .data = s->data, .payload = payload, .stream = s, .token = s->token, .then = then });
}

/* ---- The media server ---- */

static gboolean tick(gpointer p) {
    Stream *s = p;
    if (!s->token) return G_SOURCE_REMOVE;
    if (s->playing) {
        s->position += 200;
        event(s, 0, g_strdup_printf("{\"currentTime\":{\"currentTime\":%lld,\"mediaId\":\"_Old%d\"}}", (long long)s->position, s->number), NULL);
        event(s, 0, g_strdup_printf("{\"bufferRange\":{\"beginTime\":0,\"endTime\":%lld,\"remainingTime\":20,\"percent\":100}}", (long long)(s->position / 1000 + 20)), NULL);
        if (s->position >= LENGTH_MS) {
            s->playing = false;
            event(s, 0, g_strdup("{\"endOfStream\":{}}"), NULL);
        }
    }
    return G_SOURCE_CONTINUE;
}

static void start(Stream *s) {
    if (s->loaded && s->wants_play && !s->playing) {
        s->playing = true;
        event(s, 20, g_strdup("{\"playing\":{}}"), NULL);
    }
}

static void loaded(Stream *s) {
    s->loaded = true;
    GSource *t = g_timeout_source_new(200);
    g_source_set_callback(t, tick, s, NULL);
    g_source_attach(t, handle.context);
    g_source_unref(t);
    start(s);
}

static Stream *named(const char *payload) {
    const char *id = strstr(payload, "\"_Old");
    int n = id ? atoi(id + 5) : 0;
    return n >= 1 && n <= count ? &streams[n - 1] : NULL;
}

static double number(const char *payload, const char *key) {
    const char *at = strstr(payload, key);
    at = at ? strchr(at, ':') : NULL;
    return at ? atof(at + 1) : 0;
}

static bool call(const char *uri, const char *payload, Filter f, void *data, unsigned long *token) {
    unsigned long mine = ++tokens;
    if (token) *token = mine;
    const char *method = strrchr(uri, '/');
    method = method ? method + 1 : uri;
    if (!strstr(uri, "://com.webos.media/")) {
        answer(5, f, data, g_strdup("{\"returnValue\":false,\"errorCode\":-1,\"errorText\":\"Service does not exist\"}"));
        return true;
    }
    if (!strcmp(method, "load")) {
        const char *wants = getenv("OLD_TV_WANTS");
        bool typed = strstr(payload, "\"mediaTransportType\"") != NULL;
        bool window = strstr(payload, "\"windowId\":\"window_id_dummy\"") != NULL;
        write_down("load typed=%d window=%d", typed, window);
        if ((wants && !strcmp(wants, "typed") && !typed) || count == MOST) {
            answer(30, f, data, g_strdup("{\"returnValue\":false,\"errorCode\":-1,\"errorText\":\"load failed\"}"));
            return true;
        }
        Stream *s = &streams[count++];
        *s = (Stream){ .number = count };
        s->fetched = window && (wants && !strcmp(wants, "typed") ? typed : wants && !strcmp(wants, "never") ? false : !typed);
        answer(30, f, data, g_strdup_printf("{\"returnValue\":true,\"mediaId\":\"_Old%d\"}", s->number));
        return true;
    }
    Stream *s = named(payload);
    if (strcmp(method, "seek")) write_down("%s %d", method, s ? s->number : 0);
    if (!s) {
        answer(5, f, data, g_strdup("{\"returnValue\":false,\"errorText\":\"no such stream\"}"));
        return true;
    }
    if (!strcmp(method, "subscribe")) {
        s->filter = f, s->data = data, s->token = mine;
        event(s, 5, g_strdup("{\"subscribed\":true,\"returnValue\":true}"), NULL);
        if (s->fetched) {
            event(s, 200, g_strdup("{\"sourceInfo\":{\"container\":\"m3u8\",\"seekable\":true,\"programInfo\":[{\"duration\":634000,"
                                   "\"audioTrackInfo\":[{\"language\":\"rus\",\"codec\":\"AAC\",\"channels\":2}]}]}}"), NULL);
            event(s, 260, g_strdup("{\"videoInfo\":{\"mediaId\":\"x\",\"width\":1920,\"height\":1080,\"frameRate\":25,\"bitRate\":0,"
                                   "\"hdrType\":\"none\",\"scanType\":\"progressive\",\"codec\":\"H264\"}}"), NULL);
            event(s, 300, g_strdup("{\"loadCompleted\":{}}"), loaded);
        }
        return true;
    }
    if (!strcmp(method, "play")) {
        s->wants_play = true;
        start(s);
    } else if (!strcmp(method, "pause")) {
        s->wants_play = false;
        if (s->playing) {
            s->playing = false;
            event(s, 20, g_strdup("{\"paused\":{}}"), NULL);
        }
    } else if (!strcmp(method, "seek")) {
        s->position = (gint64)number(payload, "\"position\"");
        write_down("seek %d %lld", s->number, (long long)s->position);
        event(s, 60, g_strdup("{\"seekDone\":{}}"), NULL);
    } else if (!strcmp(method, "unload")) {
        s->playing = s->loaded = false;
        answer(100, f, data, g_strdup("{\"returnValue\":true}"));
        return true;
    }
    answer(5, f, data, g_strdup("{\"returnValue\":true}"));
    return true;
}

/* ---- The library ---- */

bool LSErrorInit(LSError *e) { memset(e, 0, sizeof *e); return true; }
void LSErrorFree(LSError *e) { (void)e; }

bool LSRegister(const char *name, LSHandle **out, LSError *e) {
    (void)e;
    /* The hub lets an app take only such names; none is allowed too. */
    write_down("register %s", name ? (strncmp(name, "com.webos.media.client.", 23) ? "refused" : "media client") : "nameless");
    if (name && strncmp(name, "com.webos.media.client.", 23)) return false;
    *out = &handle;
    return true;
}

bool LSUnregister(LSHandle *h, LSError *e) { (void)h; (void)e; return true; }

bool LSGmainContextAttach(LSHandle *h, GMainContext *context, LSError *e) {
    (void)e;
    /* One connection is enough here: the media server's. */
    if (!h->context) h->context = context;
    return true;
}

bool LSCall(LSHandle *h, const char *uri, const char *payload, Filter f, void *data, unsigned long *token, LSError *e) {
    (void)h; (void)e;
    return call(uri, payload, f, data, token);
}

bool LSCallOneReply(LSHandle *h, const char *uri, const char *payload, Filter f, void *data, unsigned long *token, LSError *e) {
    return LSCall(h, uri, payload, f, data, token, e);
}

bool LSCallCancel(LSHandle *h, unsigned long token, LSError *e) {
    (void)h; (void)e;
    for (int i = 0; i < count; i++)
        if (streams[i].token == token) streams[i].token = 0;
    return true;
}

const char *LSMessageGetPayload(LSMessage *m) { return m->payload; }
