/* CVJ2791-G main media list. No stock list window, synthetic file IDs or
 * unbounded list copies. See docs/NATIVE-FILES.md for field provenance. */
#ifndef AVH811_CATALOG_H
#define AVH811_CATALOG_H

extern uint32_t stock_media_begin(const void *request);
extern uint32_t stock_media_scroll(uint32_t sublist, uint32_t first);
extern uint32_t stock_media_enter(const void *request);
extern uint32_t stock_media_up(const void *request);
extern const uint8_t *stock_media_text(void);
extern const uint8_t *stock_disc_track_no(void);
extern const uint8_t *stock_disc_folder_no(void);
extern uint32_t stock_usb_pick(uint32_t folder, uint32_t file);
extern uint32_t stock_disc_pick(uint32_t folder, uint32_t file);
extern uint32_t stock_cd_pick(uint32_t track);

enum { LIST_LOADING = 1, LIST_READY, LIST_UNAVAILABLE, LIST_PLAY_SENT, LIST_LOST };
struct media_location {
    uint16_t folder, file;
    uint8_t format, type;
};
static struct {
    struct avh_catalog page;
    struct media_location origin;
    uint32_t serial, since, sampled, target;
    uint16_t folder;
    uint8_t dirty;
} listing;

static void catalog_reset(void) {
    listing.page.session = 0;
    listing.page.ticket = 0;
    listing.dirty = 0;
}

static int catalog_permitted(uint32_t front, uint32_t session) {
    return (front == AVH_SYS_DISC || front == AVH_SYS_USB) &&
           state.page == MATERIAL_PAGE_PLAYER && state.source == MATERIAL_USB &&
           session && state.session == session && input_model() && autoeq_idle() &&
           avh_media_route_live(front) && input_granted(front);
}

static uint32_t media_digits(const uint8_t *p, unsigned n) {
    uint32_t v = 0;
    if (!p) return 0;
    for (unsigned i = 0; i < n; i++) {
        if (p[i] > 9) return 0;
        v = 10 * v + p[i];
    }
    return v;
}

/* Read the digits used by the stock list's second pass. Avoid reading
 * cached values belonging to an inactive stock playback window. */
static int media_location(uint32_t front, struct media_location *loc) {
    const uint8_t *bank = stock_mix_status();
    if (!mix_status_valid(bank) || bank[0] != front) return 0;
    uint32_t file, folder = 1, form;
    int cd = 0;
    if (front == AVH_SYS_USB) {
        if (!mix_usb(front)) return 0;
        form = bank[3];
        /* Type 1 is shared with database and auxiliary audio modes.
         * Only the ordinary USB file list is bound here. */
        if (form != 3) return 0;
        /* 0x20389558(1) and 0x203894f4(1). The UI bounds the file
         * number to five digits and the request stores a halfword. */
        folder = media_digits(bank + 0x1f717, 4);
        file = media_digits(bank + 0x1f71c, 5);
    } else if (front == AVH_SYS_DISC && avh_disc_browsable(0)) {
        form = stock_disc_form();
        cd = form == 2 || form == 14;
        const uint8_t *track = stock_disc_track_no();
        if (!track) return 0;
        if (!cd) folder = media_digits(stock_disc_folder_no(), 4);
        file = cd ? media_digits(track + 4, 2) : media_digits(track + 2, 4);
    } else return 0;
    if (!folder || !file || file >= UINT16_MAX || form <= 1 || form > 255 ||
        bank != stock_mix_status() || bank[0] != front ||
        (front == AVH_SYS_USB ? bank[3] != form : stock_disc_form() != form))
        return 0;
    *loc = (struct media_location){folder, file, form, cd ? 1 : 2};
    return 1;
}

static int catalog_same_drive(void) {
    struct media_location loc;
    return catalog_permitted(listing.page.front, listing.page.session) &&
           media_location(listing.page.front, &loc) &&
           loc.type == listing.origin.type && loc.format == listing.origin.format &&
           loc.folder == listing.origin.folder && loc.file == listing.origin.file;
}

static uint32_t media_half(const uint8_t *p) {
    return p[0] | ((uint32_t)p[1] << 8);
}

static uint32_t media_word(const uint8_t *p) {
    return word((uintptr_t)p);
}

/* 0x203ee158 processes the 136-byte request asynchronously. The
 * selected source alone cannot prove that a shared list belongs to it.
 * Match the manager's acknowledged folder, media type and row IDs too. */
static const uintptr_t mgr = 0xa0470240u;
static int catalog_owner(void) {
    /* Busy state 1 only records the cursor. The dispatcher cannot load
     * the requested rows in that state (0x203eb730..0x203eb79c). */
    return !byte(0xa0471d10u) && !byte(0xa04714fcu) && byte(0xa04714fdu) != 1 &&
           byte(mgr + 0x31a) == listing.origin.type &&
           byte(mgr + 0x31d) == listing.page.front &&
           byte(mgr + 0x33f) == listing.origin.format &&
           byte(mgr + 0x35d) == listing.origin.type &&
           media_half((const uint8_t *)(mgr + 0x366)) == listing.folder;
}

static uint16_t catalog_parent(void) {
    /* The receiver copies sublist 1 to main before returning to the
     * parent. Both the main pointer and the saved sublist must agree. */
    uint16_t parent = media_half((const uint8_t *)(mgr + 0xb16));
    if (listing.origin.type != 2 || listing.folder == 1 || !parent ||
        parent == listing.folder || parent > 9999 ||
        media_half((const uint8_t *)(mgr + 0x368)) != parent ||
        !media_half((const uint8_t *)(mgr + 0xb18))) return 0;
    return parent;
}

/* Only publish the four rows the user can actually see. Stock's whole
 * list helper copies 0x257c bytes, much of it unrelated to this page. */
__attribute__((noinline))
static int catalog_read(struct avh_catalog *out) {
    const uint8_t *text = stock_media_text();
    if (((uintptr_t)text != 0xa0458a5cu && (uintptr_t)text != 0xa0458a5cu + 0x46e4) ||
        !catalog_owner()) return 0;
    const uint8_t *main = text + 0xb20;
    uint32_t total = media_word(main), base = media_word(main + 4);
    /* Stock clamps its five-line viewport to the last full screen but
     * preserves the requested first item separately (0x203eb7a0). */
    uint32_t top = media_word(main + 8), cursor = media_word(main + 12);
    uint32_t first = listing.target ? listing.target : top;
    if (!base || base > top || top > first || first > total || total > 999999 ||
        first - top > 4 || first - base >= 42 || main[16] != 1 || text[0xad9] > 1 ||
        (listing.target && cursor != first && first != top) ||
        word(mgr + 0x3bc) != total || word(mgr + 0x3c4) != top ||
        word(mgr + 0x3d0) != base)
        return 0;
    const uint32_t count = total - first < 4 ? total - first + 1 : 4;
    if (first - base + count > 42) return 0;
    avh_zero_bytes((uint8_t *)out, sizeof *out);
    out->session = listing.page.session;
    out->front = listing.page.front;
    out->first = first;
    out->total = total;
    out->folder = listing.folder;
    out->parent = catalog_parent();
    out->status = LIST_READY;
    out->prev = first > 1;
    out->next = first + count <= total;
    for (unsigned i = 0; i < count; ++i) {
        const uint32_t index = first - base + i;
        uint32_t slot = main[18 + index];
        if (slot >= 42) return 0;
        const uint8_t *row = text + 0xb5c + slot * 316;
        const uint8_t *callback = (const uint8_t *)(0xa0470614u + 44 * index);
        uint32_t kind = row[4];
        if (media_word(row) != first + i || media_word(callback) != first + i ||
            callback[4] != kind || (kind != 1 && kind != 3) ||
            media_word(callback + 8) != media_word(row + 8) ||
            media_word(callback + 12) != media_word(row + 12)) return 0;
        struct avh_file *dst = &out->rows[i];
        dst->kind = kind;
        if (kind == 1) {
            if (listing.origin.type != 2) return 0;
            /* Only a ready folder (state 2) has a usable navigation ID. */
            uint16_t folder = media_half(row + 8);
            if (row[12] == 2 && folder > 1 && folder <= 9999 && folder != listing.folder)
                dst->folder = folder;
        } else {
            dst->number = media_word(row + 12);
            dst->folder = listing.origin.type == 1 ? 1 : media_half(row + 10);
            if (dst->folder != listing.folder || !dst->number ||
                dst->number > (listing.origin.type == 1 ? 99u : 65534u))
                return 0;
            dst->current = listing.folder == listing.origin.folder &&
                           dst->number == listing.origin.file;
        }
        avh_decode_text(dst->name, sizeof dst->name, row[44 + 75], row + 44 + 9, 66);
    }
    return text == stock_media_text() && catalog_owner() &&
           media_word(main + 4) == base && media_word(main + 8) == top &&
           media_word(main + 12) == cursor && media_word(main) == total &&
           catalog_parent() == out->parent;
}

static int catalog_equal(const struct avh_catalog *a, const struct avh_catalog *b) {
    const uint8_t *x = (const uint8_t *)a, *y = (const uint8_t *)b;
    for (unsigned i = 0; i < sizeof *a; i++)
        if (x[i] != y[i]) return 0;
    return 1;
}

static void catalog_status(uint8_t status, uint32_t now) {
    listing.page.status = status;
    listing.page.ticket = 0;
    listing.since = now;
    listing.sampled = now - 150;
    listing.dirty = 1;
}

__attribute__((noinline))
static void catalog_poll(uint32_t now) {
    struct avh_catalog *p = &listing.page;
    if (!p->session) return;
    if (p->session != state.session || state.page != MATERIAL_PAGE_PLAYER) {
        catalog_reset();
        return;
    }
    /* The drive can disappear and return under a held finger. Retire the
     * ticket immediately, but wait for release before replacing the UI. */
    if (load(&state.pressed)) {
        if (p->status == LIST_READY && (!catalog_same_drive() || !catalog_owner()))
            catalog_status(LIST_LOST, now);
        return;
    }
    if ((p->status == LIST_LOADING || p->status == LIST_READY) &&
        now - listing.sampled >= 150) {
        listing.sampled = now;
        struct avh_catalog next;
        if (!catalog_same_drive()) {
            catalog_status(LIST_LOST, now);
        } else if (catalog_read(&next)) {
            next.ticket = p->ticket;
            if (!p->ticket || !catalog_equal(p, &next)) {
                if (!++listing.serial) ++listing.serial;
                next.ticket = listing.serial;
                /* The sealed object deliberately exports no libc or EABI
                 * memory helpers. Keep this bounded copy in the controller. */
                for (size_t i = 0; i < sizeof next; ++i)
                    ((uint8_t *)p)[i] = ((const uint8_t *)&next)[i];
                listing.dirty = 1;
            }
        } else if (p->status == LIST_READY) {
            catalog_status(LIST_LOST, now);
        } else if (now - listing.since >= 3000) {
            catalog_status(LIST_UNAVAILABLE, now);
        }
    }
    if (listing.dirty) {
        listing.dirty = 0;
        int last = p->status > LIST_READY;
        int32_t rc = issue(CATALOG, now, 0, p, 0, 0);
        if (last || rc < 0) catalog_reset();
    }
}

static uint32_t catalog_begin(uint32_t session, uint32_t front, uint32_t now) {
    catalog_reset();
    if (session != state.session || !session ||
        (front != AVH_SYS_USB && front != AVH_SYS_DISC)) return 0;
    listing.page.session = session;
    listing.page.front = front;
    catalog_status(LIST_UNAVAILABLE, now);
    if (byte(0xa0471d10u) || !catalog_permitted(front, session) ||
        !media_location(front, &listing.origin)) return 0;
    const struct media_location loc = listing.origin;
    _Alignas(4) uint16_t request[68];
    avh_zero_bytes((uint8_t *)request, sizeof request);
    request[0] = front | ((uint32_t)loc.type << 8);
    request[2] = loc.format;
    if (loc.type == 1) request[5] = loc.file;
    else {
        request[3] = loc.folder;
        request[4] = loc.file;
    }
    if (!catalog_same_drive() || byte(0xa0471d10u) || stock_media_begin(request) != 1)
        return 0;
    listing.target = 0;
    listing.folder = loc.folder;
    catalog_status(LIST_LOADING, now);
    return 1;
}

static uint32_t catalog_action(uint32_t op, int32_t a, uint32_t b) {
    uint32_t now = stock_tick();
    struct avh_catalog *p = &listing.page;
    if (op == AVH_ACT_MEDIA_LIST) return catalog_begin((uint32_t)a, b, now);
    if (op == AVH_ACT_LIST_BACK) {
        if (p->session != (uint32_t)a || p->front != b) return 0;
        catalog_reset();
        return 1;
    }
    if (!b || p->ticket != b || p->status != LIST_READY) return 0;
    struct avh_catalog live;
    if (!catalog_same_drive() || !catalog_read(&live)) goto stale;
    live.ticket = b;
    if (!catalog_equal(p, &live) || !catalog_same_drive() || !catalog_owner()) goto stale;
    if (op == AVH_ACT_LIST_SCROLL) {
        if ((a != -1 || !p->prev) && (a != 1 || !p->next)) return 0;
        uint32_t target = a == 1 ? p->first + 4 : p->first > 4 ? p->first - 4 : 1;
        if (stock_media_scroll(0, target) != 1) goto stale;
        listing.target = target;
        catalog_status(LIST_LOADING, now);
        return 1;
    }
    if (op == AVH_ACT_LIST_UP) {
        if (a != 0 || !live.parent) return 0;
        uint32_t request[7] = {p->front};
        if (stock_media_up(request) != 1) goto stale;
        listing.folder = live.parent;
        listing.target = 0;
        catalog_status(LIST_LOADING, now);
        return 1;
    }
    if (op != AVH_ACT_LIST_PLAY || (uint32_t)a >= 4) return 0;
    const struct avh_file *f = &live.rows[a];
    if (!f->folder || f->current) return 0;
    if (f->kind == 1) {
        uint32_t request[7] = {p->front, word(mgr + 0x3c4), f->folder};
        if (stock_media_enter(request) != 1) goto stale;
        listing.folder = f->folder;
        listing.target = 0;
        catalog_status(LIST_LOADING, now);
        return 1;
    }
    if (f->kind != 3 || !f->number) return 0;
    uint32_t sent;
    if (p->front == AVH_SYS_USB) sent = stock_usb_pick(f->folder, f->number);
    else if (listing.origin.type == 1) sent = stock_cd_pick(f->number);
    else sent = stock_disc_pick(f->folder, f->number);
    if (sent != 1) goto stale;
    catalog_status(LIST_PLAY_SENT, now);
    state.want_query = 1;
    return 1;
stale:
    catalog_status(LIST_LOST, now);
    return 0;
}
#endif
