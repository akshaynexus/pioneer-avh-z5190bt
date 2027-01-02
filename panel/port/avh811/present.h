/* Per-slot framebuffer ownership and verified handback for CVJ2791-G 8.11.
 * Included at the tail of panel/port/avh811/controller.c in place of colors(),
 * wait_idle(), settle_tainted(), and avh_present().
 *
 * Design invariants:
 * - Stock 0x20333154 normally dispatches synchronously on Task 31. Task 30
 *   is a secondary stack stress case. The presenter dispatches no UI services.
 * - Never writes to an active front slot, changed-format slot, fresh priority
 *   pixels, or service slot 3 (0xa9d38ae0).
 * - Tracks both hardware slots (0: 0xa9a252e0, 1: 0xa9baeee0) independently
 *   across successful flips, interrupted copies, loss, bypass, disabled, and
 *   unobserved direct flips (e.g. stock service mode 0x20c87c/0x20cc50).
 * - Partitions all 840x480 pixels into 56x32 = 1792 disjoint tiles aligned
 *   exactly to stock compact-panel crop boundaries (0x22c618..0x22c678):
 *     * tx=0: [0,20) left gutter; tx=55: [820,840) right gutter.
 *     * tx=1..54: [20,820) exact 800 visible compact columns (widths 14/15,
 *       symmetric around x=420 so every lower-half tile overlaps both full
 *       and 800-col cropped RGB565 rows by >= 5 32-bit words/row).
 *     * Any untouched 30x30 patch inside [20,820)x[0,480) encloses >= 1 full
 *       tile; top 16 tile-rows (tiles 0..895) equal exactly 0xc4e00 bytes.
 * - Separate gutter bits (PT_SLOT_GUTTER_LO/HI) allow fresh 800-col compact
 *   redraws (x=20..819) to pass without starvation while retaining gutter tile
 *   hashes so a later switch to 840-wide scanout still blocks stale edges.
 * - While Material owns the screen it never reads the old slot contents back.
 *   A lost frame then stays unflipped until stock redraws the slot.
 * - Copies only what Rust drew since a slot's own last frame, and only while
 *   every frame in between was Material's. See present_epoch.
 * - Writes pixels through the write-combining window when avh_construct()
 *   could map it. All reads, restores and the pill use Pioneer's window.
 * - Uses stock presenter rect strictly as negative evidence after validating
 *   the pointer lies in mapped controller RAM.
 * - Exposes state.tainted nonzero ONLY to preserve a saved stock frame in
 *   state.arena or to request an unresolved full stock redraw—never merely
 *   because a legitimate Material front buffer exists.
 */

enum {
    PT_FNV_PRIME = 16777619u,
    PT_FNV_OFFSET = 2166136261u,
    PT_FRAME_PRIME = 2246822519u,
    PT_SEED = 0x9e3779b9u,
    PT_TH = 15u,
    PT_COLS = 56u,
    PT_ROWS = HEIGHT / PT_TH,
    PT_HALF_ROWS = PT_ROWS / 2u,
    PT_TILES = PT_COLS * PT_ROWS,
    PT_HALF_TILES = PT_COLS * PT_HALF_ROWS,
    PT_PACKED_BYTES = (PT_TILES / 4u) * 11u,
    PT_MASK_WORDS = PT_TILES / 32u,
    PT_RGB565_FMT = (7u << 16) | WIDTH,
    PT_SLOT_MAT_LO = 1u << 0,    /* visible cols tx=1..54 in rows 0..15 (0..0xc4e00) hold Material */
    PT_SLOT_MAT_HI = 1u << 1,    /* visible cols tx=1..54 in rows 16..31 (0xc4e00..0x189c00) hold Material */
    PT_SLOT_MAT_ALL = PT_SLOT_MAT_LO | PT_SLOT_MAT_HI,
    PT_SLOT_SAVED = 1u << 2,     /* state.arena holds saved_stock for this slot */
    PT_SLOT_GUTTER_LO = 1u << 3, /* gutter cols tx=0,55 in rows 0..15 may still hold Material */
    PT_SLOT_GUTTER_HI = 1u << 4, /* gutter cols tx=0,55 in rows 16..31 may still hold Material */
    PT_SLOT_GUTTER_ALL = PT_SLOT_GUTTER_LO | PT_SLOT_GUTTER_HI,
    PT_SLOT_ANY_MAT = PT_SLOT_MAT_ALL | PT_SLOT_GUTTER_ALL
};

_Static_assert(WIDTH == 840u && HEIGHT == PT_ROWS * PT_TH,
               "tile grid requires 840x480 geometry");
_Static_assert((PT_TILES & 3u) == 0u && (PT_TILES & 31u) == 0u,
               "tile count must be divisible by 4 and 32");
_Static_assert(PT_HALF_ROWS * PT_TH * WIDTH * 4u == 0xc4e00u,
               "top half of tile grid must match exact RGB565 frame size");

struct present_slot_meta {
    uint32_t flags;
    uint32_t h1, h2; /* exact-frame restore checks, valid only with PT_SLOT_SAVED */
    uint16_t nonu_lo, nonu_hi; /* non-uniform tile counts in visible cols tx=1..54 */
    uint8_t tiles[PT_PACKED_BYTES]; /* 4 tiles per 11 bytes: [20:0]=hash21, [21]=nonu */
};

static struct present_slot_meta present_slots[2];
static uint32_t present_unif_mask[PT_MASK_WORDS];
static uint32_t present_reach_mask[PT_MASK_WORDS];
static uint32_t present_need_redraw;

/* Area of the canvas that each slot does not show yet: up to DIRTY_RECTS
 * rectangles {x0, y0, x1, y1}, unused ones empty. They can overlap. Written
 * only under the canvas lease. */
static uint16_t present_stale[2][DIRTY_RECTS][4];
/* Counts every presentation that could draw or flip, ours or stock's. The
 * slots hold exactly our last two frames only if present_shown (the count at
 * our last confirmed flip) directly precedes the current one. */
static uint32_t present_epoch, present_shown;
static uintptr_t present_next; /* back slot right after that flip */

static inline int present_rect_empty(const uint16_t r[4]) {
    return r[0] >= r[2] || r[1] >= r[3];
}

static inline uint32_t present_rect_size(const uint16_t r[4]) {
    return (uint32_t)(r[2] - r[0]) * (uint32_t)(r[3] - r[1]);
}

static inline void present_rect_join(uint16_t a[4], const uint16_t b[4]) {
    if (b[0] < a[0]) a[0] = b[0];
    if (b[1] < a[1]) a[1] = b[1];
    if (b[2] > a[2]) a[2] = b[2];
    if (b[3] > a[3]) a[3] = b[3];
}

/* Add one rectangle to a slot. With all entries in use, grow the one that
 * gains the fewest pixels. */
static void present_add(uint16_t stale[DIRTY_RECTS][4], const uint16_t rect[4]) {
    unsigned best = 0;
    uint32_t least = UINT32_MAX;
    for (unsigned i = 0; i < DIRTY_RECTS; ++i) {
        uint16_t both[4];
        uint32_t extra = 0;
        for (unsigned k = 0; k < 4u; ++k)
            both[k] = rect[k];
        if (!present_rect_empty(stale[i])) {
            present_rect_join(both, stale[i]);
            /* Prefer a free entry unless little or nothing is added. */
            extra = 1u + present_rect_size(both) - present_rect_size(stale[i]);
        } else {
            extra = 8u * WIDTH;
        }
        if (extra < least) {
            least = extra;
            best = i;
        }
    }
    if (present_rect_empty(stale[best]))
        for (unsigned k = 0; k < 4u; ++k)
            stale[best][k] = rect[k];
    else
        present_rect_join(stale[best], rect);
}

static void present_damage(const uint16_t rects[DIRTY_RECTS][4]) {
    for (unsigned i = 0; i < DIRTY_RECTS; ++i)
        if (!present_rect_empty(rects[i]))
            for (unsigned slot = 0; slot < 2u; ++slot)
                present_add(present_stale[slot], rects[i]);
}

static const uint16_t present_whole[DIRTY_RECTS][4] = {{0, 0, WIDTH, HEIGHT}};

static void present_damage_all(void) {
    present_damage(present_whole);
}

static inline uint32_t colors(uint32_t p) {
    uint32_t v = __builtin_bswap32(p);
    return (v >> 8) | (v << 24);
}

static int idle(void) {
    return (word(0x9c100008u) & 0x505u) == 0x505u && (word(0x9c110008u) & 0x8080u) == 0x8080u;
}

static inline uint16_t halfword(uintptr_t a) {
    return *(volatile const uint16_t *)a;
}

/* Matches stock 0x22c500 (0x22c618..0x22c678): compact scanout crops 20px on
 * each side (visible x=20..819) iff compact flag==1, vp_width==840, vp_x==0. */
static int present_is_compact_crop(void) {
    return word(0xa00096e0u) == 1u && halfword(0xa031da38u) == WIDTH && word(0xa031da30u) == 0u;
}

static inline unsigned pt_col_x0(unsigned tx) {
    if (tx == 0u)
        return 0u;
    if (tx <= 5u)
        return 20u + (tx - 1u) * 14u;
    if (tx <= 49u)
        return 90u + (tx - 6u) * 15u;
    if (tx <= 54u)
        return 750u + (tx - 50u) * 14u;
    return 820u;
}

static inline unsigned pt_col_w(unsigned tx) {
    if (tx == 0u || tx == 55u)
        return 20u;
    if (tx <= 5u || tx >= 50u)
        return 14u;
    return 15u;
}

static uintptr_t present_slot_addr(uint32_t slot) {
    return slot ? 0xa9baeee0u : 0xa9a252e0u;
}

static int wait_idle(uintptr_t dst) {
    for (unsigned n = 0; n < IDLE_SPINS; ++n) {
        if (back() != dst)
            return 0;
        if (idle())
            return 1;
    }
    return back() == dst && idle();
}

/* Factory Home has usually just queued its own drawing when it presents, so
 * the accelerator needs far longer here than between Material frames. */
static int wait_pill_idle(uintptr_t dst) {
    uint32_t start = stock_tick();
    for (unsigned n = 0; n < PILL_SPINS; ++n) {
        if (back() != dst)
            return 0;
        if (idle())
            return 1;
        if (stock_tick() - start >= PILL_WAIT_MS)
            break;
    }
    return back() == dst && idle();
}

static int present_rgb565_slot(uint32_t slot) {
    if (slot > 1u || word(0xa031de14u) != slot || word(0xa031de10u) != 1u - slot)
        return 0;
    if (word(0xa031de2cu) != 0xa031da5cu || word(0xa031da60u) != WIDTH ||
        word(0xa031da64u) != HEIGHT)
        return 0;
    uint32_t pfmt = word(0xa031da70u);
    if (pfmt != 7u && pfmt != 9u)
        return 0;
    uintptr_t desc = 0xa0641da8u + (uintptr_t)slot * 8u;
    return word(desc) == (uint32_t)present_slot_addr(slot) &&
           (word(desc + 4u) & 0xffffffu) == PT_RGB565_FMT;
}

static int wait_idle_rgb565(uint32_t slot) {
    for (unsigned n = 0; n < IDLE_SPINS; ++n) {
        if (!present_rgb565_slot(slot))
            return 0;
        if (idle())
            return 1;
    }
    return present_rgb565_slot(slot) && idle();
}

/* Contamination flags relevant to the active scanout/format of `slot`. */
static uint32_t present_required_flags(uint32_t slot) {
    if (slot > 1u)
        return 0u;
    uintptr_t expected = present_slot_addr(slot);
    if (back() == expected)
        return present_is_compact_crop() ? PT_SLOT_MAT_ALL : PT_SLOT_ANY_MAT;
    if (present_rgb565_slot(slot))
        return PT_SLOT_MAT_LO;
    return PT_SLOT_ANY_MAT;
}

static int present_slot_needs_settle(uint32_t slot) {
    if (slot > 1u)
        return 0;
    return (present_slots[slot].flags & present_required_flags(slot)) != 0u;
}

static inline uint32_t pt_mix21(uint32_t h) {
    h ^= h >> 16;
    h *= 0x85ebca6bu;
    h ^= h >> 13;
    return h & 0x1fffffu;
}

static inline void pt_set(uint8_t *buf, unsigned t, uint32_t val22) {
    uint8_t *b = buf + (t >> 2) * 11u;
    switch (t & 3u) {
    case 0u:
        b[0] = (uint8_t)(val22 & 0xffu);
        b[1] = (uint8_t)((val22 >> 8) & 0xffu);
        b[2] = (uint8_t)((b[2] & 0xc0u) | ((val22 >> 16) & 0x3fu));
        break;
    case 1u:
        b[2] = (uint8_t)((b[2] & 0x3fu) | ((val22 & 0x03u) << 6));
        b[3] = (uint8_t)((val22 >> 2) & 0xffu);
        b[4] = (uint8_t)((val22 >> 10) & 0xffu);
        b[5] = (uint8_t)((b[5] & 0xf0u) | ((val22 >> 18) & 0x0fu));
        break;
    case 2u:
        b[5] = (uint8_t)((b[5] & 0x0fu) | ((val22 & 0x0fu) << 4));
        b[6] = (uint8_t)((val22 >> 4) & 0xffu);
        b[7] = (uint8_t)((val22 >> 12) & 0xffu);
        b[8] = (uint8_t)((b[8] & 0xfcu) | ((val22 >> 20) & 0x03u));
        break;
    default:
        b[8] = (uint8_t)((b[8] & 0x03u) | ((val22 & 0x3fu) << 2));
        b[9] = (uint8_t)((val22 >> 6) & 0xffu);
        b[10] = (uint8_t)((val22 >> 14) & 0xffu);
        break;
    }
}

static inline uint32_t pt_get(const uint8_t *buf, unsigned t) {
    const uint8_t *b = buf + (t >> 2) * 11u;
    switch (t & 3u) {
    case 0u:
        return (uint32_t)b[0] | ((uint32_t)b[1] << 8) | (((uint32_t)b[2] & 0x3fu) << 16);
    case 1u:
        return ((uint32_t)b[2] >> 6) | ((uint32_t)b[3] << 2) | ((uint32_t)b[4] << 10) |
               (((uint32_t)b[5] & 0x0fu) << 18);
    case 2u:
        return ((uint32_t)b[5] >> 4) | ((uint32_t)b[6] << 4) | ((uint32_t)b[7] << 12) |
               (((uint32_t)b[8] & 0x03u) << 20);
    default:
        return ((uint32_t)b[8] >> 2) | ((uint32_t)b[9] << 6) | ((uint32_t)b[10] << 14);
    }
}

static inline int pt_bit_get(const uint32_t *m, unsigned t) {
    return (int)((m[t >> 5] >> (t & 31u)) & 1u);
}

static inline void pt_bit_set(uint32_t *m, unsigned t) {
    m[t >> 5] |= 1u << (t & 31u);
}

/* Recompute state.tainted: nonzero ONLY when a saved stock arena must be
 * preserved or an unresolved stock redraw has been requested. */
static void present_sync_tainted(void) {
    uint32_t cur = word(0xa031de14u);
    /* An unobserved flip or rotation invalidates saved_stock for any slot that
     * is no longer BACK_SLOT (we must never restore into an active front slot),
     * while preserving MAT_LO/MAT_HI/GUTTER ownership bits on that slot. */
    for (uint32_t s = 0; s < 2u; ++s) {
        if ((present_slots[s].flags & PT_SLOT_SAVED) && cur <= 1u && cur != s)
            present_slots[s].flags &= ~PT_SLOT_SAVED;
    }
    if (present_slots[0].flags & PT_SLOT_SAVED) {
        store(&state.tainted, (uint32_t)present_slot_addr(0u));
        return;
    }
    if (present_slots[1].flags & PT_SLOT_SAVED) {
        store(&state.tainted, (uint32_t)present_slot_addr(1u));
        return;
    }
    if (present_need_redraw) {
        uint32_t target = (cur <= 1u && (present_slots[cur].flags & PT_SLOT_ANY_MAT))
                              ? (uint32_t)present_slot_addr(cur)
                              : (present_slots[0].flags & PT_SLOT_ANY_MAT)
                                    ? (uint32_t)present_slot_addr(0u)
                                    : (present_slots[1].flags & PT_SLOT_ANY_MAT)
                                          ? (uint32_t)present_slot_addr(1u)
                                          : 0u;
        if (!target)
            present_need_redraw = 0u;
        store(&state.tainted, target);
        return;
    }
    store(&state.tainted, 0u);
}

/* Negative-evidence check on stock presenter rect {x0, y0, x1, y1}.
 * Only dereferences pointers strictly within mapped controller RAM.
 * Empty/invalid/NULL rects return 0 (inconclusive, never assumed full). */
static int present_rect_is_partial(const void *rect) {
    uintptr_t p = (uintptr_t)rect;
    if (p < 0xa0005000u || p > 0xa0d92398u || (p & 3u) != 0u)
        return 0;
    const volatile int32_t *r = (const volatile int32_t *)p;
    int32_t x0 = r[0], y0 = r[1], x1 = r[2], y1 = r[3];
    if (x0 < 0 || y0 < 0 || x1 > (int32_t)WIDTH || y1 > (int32_t)HEIGHT || x0 >= x1 || y0 >= y1)
        return 0;
    int compact = present_is_compact_crop();
    int32_t vx0 = compact ? 20 : 0;
    int32_t vx1 = compact ? 820 : (int32_t)WIDTH;
    return x0 > vx0 || y0 > 0 || x1 < vx1 || y1 < (int32_t)HEIGHT;
}

/* Check whether neighbor tile (ny, nx) shares color `c` on its immediate edge
 * bordering (ty, tx). */
static int present_neighbor_edge_has(const volatile uint32_t *out, unsigned ty, unsigned tx,
                                     unsigned ny, unsigned nx, uint32_t c) {
    unsigned x0 = pt_col_x0(tx);
    unsigned tw = pt_col_w(tx);
    if (ny < ty) {
        unsigned y = ty * PT_TH - 1u;
        for (unsigned dx = 0u; dx < tw; ++dx)
            if (out[y * WIDTH + x0 + dx] == c)
                return 1;
    } else if (ny > ty) {
        unsigned y = (ty + 1u) * PT_TH;
        for (unsigned dx = 0u; dx < tw; ++dx)
            if (out[y * WIDTH + x0 + dx] == c)
                return 1;
    } else if (nx < tx) {
        unsigned x = x0 - 1u;
        unsigned y0 = ty * PT_TH;
        for (unsigned dy = 0u; dy < PT_TH; ++dy)
            if (out[(y0 + dy) * WIDTH + x] == c)
                return 1;
    } else if (nx > tx) {
        unsigned x = x0 + tw;
        unsigned y0 = ty * PT_TH;
        for (unsigned dy = 0u; dy < PT_TH; ++dy)
            if (out[(y0 + dy) * WIDTH + x] == c)
                return 1;
    }
    return 0;
}

/* Verify that every uniform tile in `present_unif_mask` within
 * [ty_start, ty_end) x [tx_start, tx_end) is continuous with a newly
 * overwritten neighbor sharing the exact same color `c`. */
static int present_verify_uniform_matches(const volatile uint32_t *out, unsigned ty_start,
                                          unsigned ty_end, unsigned tx_start, unsigned tx_end) {
    for (unsigned w = 0u; w < PT_MASK_WORDS; ++w)
        present_reach_mask[w] = 0u;

    for (unsigned ty = ty_start; ty < ty_end; ++ty) {
        for (unsigned tx = tx_start; tx < tx_end; ++tx) {
            unsigned t = ty * PT_COLS + tx;
            if (!pt_bit_get(present_unif_mask, t))
                continue;
            uint32_t c = out[(ty * PT_TH) * WIDTH + pt_col_x0(tx)];
            int ok = 0;
            if (ty > ty_start && !pt_bit_get(present_unif_mask, t - PT_COLS) &&
                present_neighbor_edge_has(out, ty, tx, ty - 1u, tx, c))
                ok = 1;
            else if (ty + 1u < ty_end && !pt_bit_get(present_unif_mask, t + PT_COLS) &&
                     present_neighbor_edge_has(out, ty, tx, ty + 1u, tx, c))
                ok = 1;
            else if (tx > tx_start && !pt_bit_get(present_unif_mask, t - 1u) &&
                     present_neighbor_edge_has(out, ty, tx, ty, tx - 1u, c))
                ok = 1;
            else if (tx + 1u < tx_end && !pt_bit_get(present_unif_mask, t + 1u) &&
                     present_neighbor_edge_has(out, ty, tx, ty, tx + 1u, c))
                ok = 1;
            if (ok)
                pt_bit_set(present_reach_mask, t);
        }
    }

    for (unsigned pass = 0u; pass < PT_COLS + PT_ROWS; ++pass) {
        int progressed = 0;
        for (unsigned ty = ty_start; ty < ty_end; ++ty) {
            for (unsigned tx = tx_start; tx < tx_end; ++tx) {
                unsigned t = ty * PT_COLS + tx;
                if (!pt_bit_get(present_unif_mask, t) || pt_bit_get(present_reach_mask, t))
                    continue;
                uint32_t c = out[(ty * PT_TH) * WIDTH + pt_col_x0(tx)];
                int ok = 0;
                if (ty > ty_start && pt_bit_get(present_reach_mask, t - PT_COLS) &&
                    out[((ty - 1u) * PT_TH) * WIDTH + pt_col_x0(tx)] == c)
                    ok = 1;
                else if (ty + 1u < ty_end && pt_bit_get(present_reach_mask, t + PT_COLS) &&
                         out[((ty + 1u) * PT_TH) * WIDTH + pt_col_x0(tx)] == c)
                    ok = 1;
                else if (tx > tx_start && pt_bit_get(present_reach_mask, t - 1u) &&
                         out[(ty * PT_TH) * WIDTH + pt_col_x0(tx - 1u)] == c)
                    ok = 1;
                else if (tx + 1u < tx_end && pt_bit_get(present_reach_mask, t + 1u) &&
                         out[(ty * PT_TH) * WIDTH + pt_col_x0(tx + 1u)] == c)
                    ok = 1;
                if (ok) {
                    pt_bit_set(present_reach_mask, t);
                    progressed = 1;
                }
            }
        }
        if (!progressed)
            break;
    }

    for (unsigned w = 0u; w < PT_MASK_WORDS; ++w) {
        if ((present_unif_mask[w] & ~present_reach_mask[w]) != 0u)
            return 0;
    }
    return 1;
}

/* Settle a Material-contaminated BACK_SLOT before allowing stock_present().
 * `locked` indicates whether the caller already holds state.busy via enter().
 * `keep_focus` preserves LOST=0/REPAINT=1 on clean pass-through during a
 * transient !idle() while Home still owns the display.
 * Never modifies a changed-format slot, active front slot, service slot, busy
 * slot, or new priority pixels. Returns the avh_present() return value. */
static void present_draw_glyph2x(volatile uint32_t *out, int x0, int y0,
                                   const uint8_t rows[7], uint32_t fg) {
    for (int gy = 0; gy < 7; ++gy) {
        uint8_t bits = rows[gy];
        for (int gx = 0; gx < 5; ++gx) {
            if (!(bits & (uint8_t)(0x10u >> gx)))
                continue;
            int px = x0 + gx * 2;
            int py = y0 + gy * 2;
            out[(unsigned)py * WIDTH + (unsigned)px] = fg;
            out[(unsigned)py * WIDTH + (unsigned)(px + 1)] = fg;
            out[(unsigned)(py + 1) * WIDTH + (unsigned)px] = fg;
            out[(unsigned)(py + 1) * WIDTH + (unsigned)(px + 1)] = fg;
        }
    }
}

/* Draw a crisp Material You return pill onto Pioneer's Factory Home and
 * expanded Factory AV Source Grid while pioneer_return_offered().
 * Strictly writes only inside [PILL_X, PILL_X+PILL_W) x [PILL_Y, PILL_Y+PILL_H)
 * on the validated inactive format-9 back slot when hardware is idle. */
__attribute__((noinline))
static void present_draw_pioneer_return_button(uintptr_t dst) {
    static const uint8_t glyphs[8][7] = {
        {0x11, 0x1b, 0x15, 0x15, 0x11, 0x11, 0x11}, /* 0: M */
        {0x0e, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11}, /* 1: A */
        {0x1f, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04}, /* 2: T */
        {0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x1f}, /* 3: E */
        {0x1e, 0x11, 0x11, 0x1e, 0x14, 0x12, 0x11}, /* 4: R */
        {0x0e, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0e}, /* 5: I */
        {0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1f}, /* 6: L */
        {0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e}, /* 7: U */
    };
    static const uint8_t word_material[8] = {0, 1, 2, 3, 4, 5, 1, 6};
    static const uint8_t word_ui[2] = {7, 5};
    if (!pioneer_pill_eligible() || !dst || back() != dst) {
        if (pioneer_return_offered())
            state.button_result = 2;
        return;
    }
    if (!wait_pill_idle(dst)) {
        state.button_result = 3;
        return;
    }
    state.button_result = 1;
    volatile uint32_t *out = (volatile uint32_t *)dst;
    int pressed = state.pioneer_pill_down != 0;
    uint32_t fill = pressed ? 0xff2a5a8fu : 0xff1c3d63u;
    uint32_t border = pressed ? 0xffc2dcffu : 0xff8ab4f8u;
    uint32_t accent = 0xffa8c7fau;
    uint32_t fg = 0xffeef4ffu;
    int r2_out = PILL_R * PILL_R;
    int r2_in = (PILL_R - 2) * (PILL_R - 2);
    for (int dy = 0; dy < PILL_H; ++dy) {
        int vy = (dy < PILL_R) ? (PILL_R - 1 - dy)
                               : (dy >= PILL_H - PILL_R ? dy - (PILL_H - PILL_R) : 0);
        int wy = PILL_Y + dy;
        for (int dx = 0; dx < PILL_W; ++dx) {
            int vx = (dx < PILL_R) ? (PILL_R - 1 - dx)
                                   : (dx >= PILL_W - PILL_R ? dx - (PILL_W - PILL_R) : 0);
            int d2 = vx * vx + vy * vy;
            if (d2 > r2_out)
                continue;
            int is_border = (dx < 2 || dx >= PILL_W - 2 || dy < 2 || dy >= PILL_H - 2 ||
                             d2 > r2_in);
            out[(unsigned)wy * WIDTH + (unsigned)(PILL_X + dx)] = is_border ? border : fill;
        }
    }
    /* 2x2 Material grid icon centered above text. */
    for (int row = 0; row < 2; ++row) {
        for (int col = 0; col < 2; ++col) {
            int bx = PILL_X + 46 + col * 13;
            int by = PILL_Y + 13 + row * 13;
            for (int dy = 0; dy < 9; ++dy) {
                for (int dx = 0; dx < 9; ++dx) {
                    if ((dx == 0 || dx == 8) && (dy == 0 || dy == 8))
                        continue;
                    out[(unsigned)(by + dy) * WIDTH + (unsigned)(bx + dx)] = accent;
                }
            }
        }
    }
    /* "MATERIAL" (8 chars * 11 - 1 = 87 px) and "UI" (24 px) centered. */
    for (unsigned i = 0; i < 8u; ++i)
        present_draw_glyph2x(out, PILL_X + 13 + (int)(i * 11u), PILL_Y + 44,
                             glyphs[word_material[i]], fg);
    present_draw_glyph2x(out, PILL_X + 45, PILL_Y + 64, glyphs[word_ui[0]], fg);
    present_draw_glyph2x(out, PILL_X + 59, PILL_Y + 64, glyphs[word_ui[1]], fg);
    __asm__ volatile("dsb sy" ::: "memory");
}

static uint32_t present_settle_slot(uint32_t slot, const void *rect, int locked, int keep_focus) {
    struct present_slot_meta *s = &present_slots[slot];
    uintptr_t expected = present_slot_addr(slot);
    uintptr_t dst = back();
    int is_fmt9 = (dst == expected);
    int is_rgb565 = (!is_fmt9 && present_rgb565_slot(slot));

    if (!is_fmt9 && !is_rgb565) {
        store(&state.visible, 0u);
        store(&state.lost, 1u);
        present_need_redraw = 1u;
        present_sync_tainted();
        if (locked)
            leave();
        return 1u;
    }

    if (is_rgb565 && !(s->flags & PT_SLOT_MAT_LO)) {
        s->flags &= ~PT_SLOT_SAVED;
        store(&state.visible, 0u);
        store(&state.lost, load(&state.focus) ? 1u : 0u);
        present_sync_tainted();
        if (locked)
            leave();
        return stock_present(rect);
    }

    /* Bounded wait for accelerator idle. Even if still busy after bound, a
     * read-only tile scan can still distinguish a fully overwritten clean stock
     * frame (zero writes) from untouched/partial Material (which blocks); writes
     * (saved_stock restore) strictly require is_fmt9 && idle(). */
    int is_idle = is_fmt9 ? wait_idle(expected) : wait_idle_rgb565(slot);

    if ((s->flags & PT_SLOT_SAVED) && !locked) {
        if (!enter()) {
            store(&state.visible, 0u);
            store(&state.lost, 1u);
            present_need_redraw = 1u;
            present_sync_tainted();
            return 1u;
        }
        locked = 1;
    }

    /* Re-validate slot, descriptor, and compact scanout mode right before scan. */
    dst = back();
    is_fmt9 = (dst == expected);
    is_rgb565 = (!is_fmt9 && present_rgb565_slot(slot));
    if (!is_fmt9 && !is_rgb565) {
        store(&state.visible, 0u);
        store(&state.lost, 1u);
        present_need_redraw = 1u;
        present_sync_tainted();
        if (locked)
            leave();
        return 1u;
    }
    if (is_idle)
        is_idle = idle();

    int compact = is_fmt9 && present_is_compact_crop();
    unsigned ty_start = 0u, ty_end = PT_ROWS;
    int check_lo = 0, check_hi = 0;
    if (is_rgb565) {
        ty_start = 0u;
        ty_end = PT_HALF_ROWS;
        check_lo = 1;
    } else {
        uint32_t lo_bits = compact ? PT_SLOT_MAT_LO : (PT_SLOT_MAT_LO | PT_SLOT_GUTTER_LO);
        uint32_t hi_bits = compact ? PT_SLOT_MAT_HI : (PT_SLOT_MAT_HI | PT_SLOT_GUTTER_HI);
        check_lo = (s->flags & lo_bits) != 0u;
        check_hi = (s->flags & hi_bits) != 0u;
        if (!check_lo && !check_hi) {
            /* Clean for the current scanout mode (e.g. only invisible compact
             * gutters remain while compact crop is active). */
            s->flags &= ~PT_SLOT_SAVED;
            present_need_redraw = 0u;
            present_sync_tainted();
            store(&state.visible, 0u);
            if (!keep_focus)
                store(&state.lost, load(&state.focus) ? 1u : 0u);
            if (locked)
                leave();
            return stock_present(rect);
        }
        ty_start = check_lo ? 0u : PT_HALF_ROWS;
        ty_end = check_hi ? PT_ROWS : PT_HALF_ROWS;
    }

    int check_full_saved = is_fmt9 && is_idle && ((s->flags & PT_SLOT_SAVED) != 0u) &&
                           ty_start == 0u && ty_end == PT_ROWS;
    /* In compact mode we require visible columns [1..55) to be clean, while
     * still scanning gutters [0,55] to detect untouched saved Material and to
     * clear PT_SLOT_GUTTER_* opportunistically when stock writes all 840 cols. */
    unsigned req_tx_start = compact ? 1u : 0u;
    unsigned req_tx_end = compact ? (PT_COLS - 1u) : PT_COLS;
    int checking_vis = is_rgb565 || ((check_lo && (s->flags & PT_SLOT_MAT_LO)) ||
                                     (check_hi && (s->flags & PT_SLOT_MAT_HI)));

    for (unsigned w = 0u; w < PT_MASK_WORDS; ++w)
        present_unif_mask[w] = 0u;

    const volatile uint32_t *out = (const volatile uint32_t *)expected;
    uint32_t h1 = PT_FNV_OFFSET, h2 = PT_SEED;
    uint32_t req_first = 0u;
    int req_first_set = 0;
    int req_all_uniform = 1;
    unsigned matched_full_all = 0u;
    unsigned req_matched_all = 0u, req_matched_nonu = 0u, req_matched_unif = 0u;
    unsigned gut_lo_matched = 0u, gut_hi_matched = 0u;

    for (unsigned ty = ty_start; ty < ty_end; ++ty) {
        int in_lo = (ty < PT_HALF_ROWS);
        int half_has_vis = is_rgb565 || ((s->flags & (in_lo ? PT_SLOT_MAT_LO : PT_SLOT_MAT_HI)) != 0u);
        int half_has_gut = is_rgb565 || ((s->flags & (in_lo ? PT_SLOT_GUTTER_LO : PT_SLOT_GUTTER_HI)) != 0u);
        for (unsigned tx = 0u; tx < PT_COLS; ++tx) {
            unsigned t = ty * PT_COLS + tx;
            unsigned x0 = pt_col_x0(tx);
            unsigned tw = pt_col_w(tx);
            int is_gutter = (tx == 0u || tx == PT_COLS - 1u);
            int in_req_cols = (tx >= req_tx_start && tx < req_tx_end);
            int tile_req = in_req_cols && (is_gutter ? half_has_gut : half_has_vis);

            uint32_t th = PT_FNV_OFFSET ^ (t * PT_SEED);
            uint32_t first = 0u;
            uint32_t nonu = 0u;
            for (unsigned dy = 0u; dy < PT_TH; ++dy) {
                unsigned row_base = (ty * PT_TH + dy) * WIDTH + x0;
                for (unsigned dx = 0u; dx < tw; ++dx) {
                    uint32_t bgra = out[row_base + dx];
                    if (dy == 0u && dx == 0u)
                        first = bgra;
                    else if (bgra != first)
                        nonu = 1u;
                    if (in_req_cols) {
                        if (!req_first_set) {
                            req_first = bgra;
                            req_first_set = 1;
                        } else if (bgra != req_first) {
                            req_all_uniform = 0;
                        }
                    }
                    th = (th ^ bgra) * PT_FNV_PRIME;
                    if (check_full_saved) {
                        h1 = (h1 ^ bgra) * PT_FNV_PRIME;
                        h2 = ((h2 << 5) ^ (h2 >> 27) ^ bgra) * PT_FRAME_PRIME;
                    }
                }
            }
            uint32_t stored = pt_get(s->tiles, t);
            uint32_t cur_val = pt_mix21(th) | (nonu << 21);
            if (cur_val == stored) {
                ++matched_full_all;
                if (is_gutter) {
                    if (in_lo)
                        ++gut_lo_matched;
                    else
                        ++gut_hi_matched;
                }
                if (tile_req) {
                    ++req_matched_all;
                    if (stored >> 21) {
                        ++req_matched_nonu;
                    } else {
                        ++req_matched_unif;
                        pt_bit_set(present_unif_mask, t);
                    }
                }
            }
        }
    }

    /* Case 1: Exact untouched Material in format 9 with saved_stock in arena.
     * Restore original stock frame byte-for-byte while slot & idle still hold. */
    if (check_full_saved && h1 == s->h1 && h2 == s->h2 && matched_full_all == PT_TILES) {
        if (!state.arena || back() != expected || !idle()) {
            store(&state.visible, 0u);
            store(&state.lost, 1u);
            present_need_redraw = 1u;
            present_sync_tainted();
            if (locked)
                leave();
            return 1u;
        }
        volatile uint32_t *wout = (volatile uint32_t *)expected;
        const uint32_t *saved = (const uint32_t *)state.arena;
        for (unsigned i = 0u; i < PIXELS; ++i)
            wout[i] = saved[i];
        __asm__ volatile("dsb sy" ::: "memory");
        int ok = (back() == expected && idle());
        if (ok) {
            s->flags = 0u;
            present_need_redraw = 0u;
        } else {
            present_need_redraw = 1u;
        }
        present_sync_tainted();
        store(&state.visible, 0u);
        store(&state.lost, 1u);
        state.pixels = 0;
        if (ok)
            present_draw_pioneer_return_button(expected);
        if (locked)
            leave();
        return ok ? stock_present(rect) : 1u;
    }

    /* Case 2: Determine whether the required region is a verified clean full
     * overwrite. Negative evidence from rect or any untouched non-uniform tile
     * in the required scanout immediately rejects as partial. */
    unsigned expected_vis_nonu = 0u;
    if (check_lo && (is_rgb565 || (s->flags & PT_SLOT_MAT_LO)))
        expected_vis_nonu += s->nonu_lo;
    if (check_hi && (s->flags & PT_SLOT_MAT_HI))
        expected_vis_nonu += s->nonu_hi;
    int nonu_ok = !checking_vis || (expected_vis_nonu > 0u);

    int clean = 0;
    if (!present_rect_is_partial(rect) && req_matched_nonu == 0u) {
        if (req_matched_all == 0u) {
            clean = 1;
        } else if (nonu_ok && req_all_uniform) {
            clean = 1;
        } else if (nonu_ok && req_matched_unif > 0u &&
                   present_verify_uniform_matches(out, ty_start, ty_end, req_tx_start, req_tx_end)) {
            clean = 1;
        }
    }

    /* Re-verify descriptor and scanout crop mode before flipping (zero writes). */
    int still_valid = is_fmt9 ? (back() == expected && present_is_compact_crop() == compact)
                              : present_rgb565_slot(slot);
    if (clean && still_valid) {
        if (is_rgb565) {
            /* Service/RGB565 cleanly overwrote bytes 0..0xc4e00; retain MAT_HI
             * and GUTTER bits so a later 32-bit return (compact or 840-wide)
             * never promotes stale upper-half or gutter bytes. */
            s->flags &= ~(PT_SLOT_MAT_LO | PT_SLOT_SAVED);
        } else {
            if (check_lo) {
                s->flags &= ~PT_SLOT_MAT_LO;
                if (!compact || gut_lo_matched == 0u)
                    s->flags &= ~PT_SLOT_GUTTER_LO;
            }
            if (check_hi) {
                s->flags &= ~PT_SLOT_MAT_HI;
                if (!compact || gut_hi_matched == 0u)
                    s->flags &= ~PT_SLOT_GUTTER_HI;
            }
            s->flags &= ~PT_SLOT_SAVED;
        }
        present_need_redraw = 0u;
        present_sync_tainted();
        store(&state.visible, 0u);
        if (!keep_focus)
            store(&state.lost, load(&state.focus) ? 1u : 0u);
        if (is_fmt9)
            present_draw_pioneer_return_button(expected);
        if (locked)
            leave();
        return stock_present(rect);
    }

    /* Partial draw, busy interruption, or untouched retired Material slot:
     * never overwrite new owner's pixels and never flip stale Material. */
    if (matched_full_all < (ty_end - ty_start) * PT_COLS) {
        /* Slot was partially modified: saved_stock must no longer be restored
         * over a new owner's partial draw. */
        s->flags &= ~PT_SLOT_SAVED;
    }
    present_need_redraw = 1u;
    present_sync_tainted();
    store(&state.visible, 0u);
    store(&state.lost, 1u);
    if (locked)
        leave();
    return 1u;
}

/* Four pixels per store multiple, so the write-combining window sees bursts
 * instead of single words. One block per group keeps the compiler from
 * hoisting a row and spilling it into the stock task stack. Words only, so
 * strict alignment holds. Same order as the per-pixel FNV in the handback
 * checks. */
static inline __attribute__((always_inline))
uint32_t present_write_fixed(volatile uint32_t *out, const uint32_t *src,
                             unsigned tw, uint32_t th) {
    uint32_t first = src[0], diff = 0;
    for (unsigned dy = 0; dy < PT_TH; ++dy) {
#pragma clang loop unroll(full)
        for (unsigned n = tw / 4u; n; --n) {
            uint32_t tmp;
            __asm__ volatile("ldmia %[s]!, {r4, r5, r6, r7}\n\t"
                             "eor %[tmp], r4, %[first]\n\t"
                             "orr %[diff], %[diff], %[tmp]\n\t"
                             "eor %[tmp], r5, %[first]\n\t"
                             "orr %[diff], %[diff], %[tmp]\n\t"
                             "eor %[tmp], r6, %[first]\n\t"
                             "orr %[diff], %[diff], %[tmp]\n\t"
                             "eor %[tmp], r7, %[first]\n\t"
                             "orr %[diff], %[diff], %[tmp]\n\t"
                             "rev r4, r4\n\t" /* colors() */
                             "rev r5, r5\n\t"
                             "rev r6, r6\n\t"
                             "rev r7, r7\n\t"
                             "ror r4, r4, #8\n\t"
                             "ror r5, r5, #8\n\t"
                             "ror r6, r6, #8\n\t"
                             "ror r7, r7, #8\n\t"
                             "stmia %[o]!, {r4, r5, r6, r7}\n\t"
                             "eor %[th], %[th], r4\n\t"
                             "mul %[th], %[th], %[prime]\n\t"
                             "eor %[th], %[th], r5\n\t"
                             "mul %[th], %[th], %[prime]\n\t"
                             "eor %[th], %[th], r6\n\t"
                             "mul %[th], %[th], %[prime]\n\t"
                             "eor %[th], %[th], r7\n\t"
                             "mul %[th], %[th], %[prime]"
                             : [s] "+&r"(src), [o] "+&r"(out), [diff] "+&r"(diff),
                               [th] "+&r"(th), [tmp] "=&r"(tmp)
                             : [first] "r"(first), [prime] "r"(PT_FNV_PRIME)
                             : "r4", "r5", "r6", "r7", "memory");
        }
#pragma clang loop unroll(full)
        for (unsigned n = tw % 4u; n; --n) {
            uint32_t rgba = *src++;
            uint32_t bgra = colors(rgba);
            diff |= rgba ^ first;
            *out++ = bgra;
            th = (th ^ bgra) * PT_FNV_PRIME;
        }
        src += WIDTH - tw;
        out += WIDTH - tw;
    }
    return pt_mix21(th) | ((uint32_t)(diff != 0) << 21);
}

__attribute__((noinline))
static uint32_t present_write_tile(volatile uint32_t *out, const uint32_t *src,
                                   unsigned tw, uint32_t th) {
    if (tw == 15u)
        return present_write_fixed(out, src, 15u, th);
    if (tw == 14u)
        return present_write_fixed(out, src, 14u, th);
    return present_write_fixed(out, src, 20u, th);
}

/* Does slot tile `t` still hold exactly the mixed pixels we put there? */
__attribute__((noinline))
static int present_tile_matches(const volatile uint32_t *out, unsigned t, unsigned base,
                                unsigned tw, uint32_t stored) {
    uint32_t first = out[base], diff = 0;
    uint32_t th = ((PT_FNV_OFFSET ^ (t * PT_SEED)) ^ first) * PT_FNV_PRIME;
    for (unsigned dy = 0; dy < PT_TH; ++dy) {
        unsigned row = base + dy * WIDTH;
        for (unsigned dx = (dy == 0); dx < tw; ++dx) {
            uint32_t px = out[row + dx];
            diff |= px ^ first;
            th = (th ^ px) * PT_FNV_PRIME;
        }
    }
    return (pt_mix21(th) | (diff ? 1u << 21 : 0u)) == stored;
}

/* A single matching mixed visible tile disqualifies the whole slot as a
 * restore source. A miss proves nothing, so fall back to the full check.
 * Exclude gutters and halves already cleared by stock (including RGB565). */
static int present_has_witness(const struct present_slot_meta *s, uint32_t prior_flags,
                               const volatile uint32_t *out) {
    unsigned remaining = 3;
    for (unsigned ty = 0; ty < PT_ROWS; ++ty) {
        if (!(prior_flags & (ty < PT_HALF_ROWS ? PT_SLOT_MAT_LO : PT_SLOT_MAT_HI)))
            continue;
        for (unsigned tx = 1; tx < PT_COLS - 1; ++tx) {
            unsigned t = ty * PT_COLS + tx;
            uint32_t stored = pt_get(s->tiles, t);
            if (!(stored >> 21))
                continue;
            if (present_tile_matches(out, t, ty * PT_TH * WIDTH + pt_col_x0(tx),
                                     pt_col_w(tx), stored))
                return 1;
            if (!--remaining)
                return 0;
        }
    }
    return 0;
}

static inline int present_tile_stale(const uint16_t rects[DIRTY_RECTS][4], unsigned ty,
                                     unsigned tx) {
    unsigned x0 = pt_col_x0(tx), y0 = ty * PT_TH, x1 = x0 + pt_col_w(tx);
    for (const uint16_t *r = rects[0]; r != rects[DIRTY_RECTS]; r += 4)
        if (y0 < r[3] && y0 + PT_TH > r[1] && x0 < r[2] && x1 > r[0])
            return 1;
    return 0;
}

/* Skipping a tile relies on the slot still holding it. present_epoch already
 * says so. Also read a few skipped tiles back, a different set each frame,
 * and refuse the partial copy if any of them changed. */
enum { PT_PROBES = 16, PT_PROBE_STEP = 299 /* coprime to PT_TILES */ };
__attribute__((noinline))
static int present_kept(const struct present_slot_meta *s, const volatile uint32_t *out,
                        const uint16_t rects[DIRTY_RECTS][4], uint32_t seed) {
    unsigned t = (seed * 97u) & 1023u, found = 0, detail = 0;
    for (unsigned n = 0; n < PT_TILES && (found < PT_PROBES || !detail); ++n) {
        t += PT_PROBE_STEP;
        if (t >= PT_TILES)
            t -= PT_TILES;
        uint32_t stored = pt_get(s->tiles, t);
        /* A plain tile can also show an overwrite. One with detail must match. */
        if (found >= PT_PROBES && !(stored >> 21))
            continue;
        unsigned ty = t / PT_COLS, tx = t - ty * PT_COLS;
        if (present_tile_stale(rects, ty, tx))
            continue;
        if (!present_tile_matches(out, t, ty * PT_TH * WIDTH + pt_col_x0(tx), pt_col_w(tx), stored))
            return 0;
        detail |= stored >> 21;
        ++found;
    }
    return detail != 0;
}

/* Write-only copy of every tile that touches `rects`. The hashes of skipped
 * tiles still describe the slot, so the handback checks cover all tiles.
 * Returns the number of tiles written. */
__attribute__((noinline))
static unsigned present_copy(struct present_slot_meta *s, uintptr_t dst, const uint32_t *src,
                             const uint16_t rects[DIRTY_RECTS][4]) {
    const volatile uint32_t *slot = (const volatile uint32_t *)dst;
    volatile uint32_t *out = (volatile uint32_t *)(dst + state.fb_off);
    unsigned nonu[2] = {0, 0}, count = 0, last = 0, last_w = 1;
    /* The idle and descriptor checks must complete before Normal memory
     * writes, which are not ordered against Device reads. */
    __asm__ volatile("dmb sy" ::: "memory");
    for (unsigned ty = 0; ty < PT_ROWS; ++ty) {
        for (unsigned tx = 0; tx < PT_COLS; ++tx) {
            unsigned t = ty * PT_COLS + tx;
            uint32_t val;
            if (present_tile_stale(rects, ty, tx)) {
                last = ty * PT_TH * WIDTH + pt_col_x0(tx);
                last_w = pt_col_w(tx);
                val = present_write_tile(out + last, src + last, last_w,
                                         PT_FNV_OFFSET ^ (t * PT_SEED));
                pt_set(s->tiles, t, val);
                ++count;
            } else {
                val = pt_get(s->tiles, t);
            }
            if ((val >> 21) && tx && tx != PT_COLS - 1u)
                ++nonu[ty >= PT_HALF_ROWS];
        }
    }
    s->nonu_lo = (uint16_t)nonu[0];
    s->nonu_hi = (uint16_t)nonu[1];
    /* Drain the CPU, then read the last lines written back through the stock
     * window, so none is still waiting in an outer store buffer at the flip. */
    __asm__ volatile("dsb sy" ::: "memory");
    if (count && state.fb_off) {
        for (unsigned dy = 0; dy < PT_TH; ++dy) {
            (void)slot[last + dy * WIDTH];
            (void)slot[last + dy * WIDTH + last_w - 1u];
        }
        __asm__ volatile("dsb sy" ::: "memory");
    }
    return count;
}

/* The presenter and every avh_call() hold state.busy exclusively. Presentation
 * runs on the caller's stock stack and never enters Rust, so the top 7 KiB of
 * the idle private stack can hold one exact color per tile until leave().
 * avh_construct() checks the 48 KiB extent and the guard stays at its floor. */
_Static_assert(PT_TILES * sizeof(uint32_t) + sizeof(GUARD) <= 49152u,
               "tile colors must fit above the private stack guard");

/* Only the lease holder writes s->tiles. Bit 21 records full-word inequality
 * during this copy, independent of the hash. Stock can change a slot during
 * the flip, so never expand a post-flip sample into a whole tile. Use the
 * original color for uniform tiles and retain per-pixel reads for mixed ones.
 * Restore both gutters, even when the current scanout crops them. */
static void present_restore_canvas(uint32_t *src, const volatile uint32_t *out,
                                   const struct present_slot_meta *s, const uint32_t *tile_colors) {
    for (unsigned ty = 0; ty < PT_ROWS; ++ty) {
        for (unsigned tx = 0; tx < PT_COLS; ++tx) {
            unsigned t = ty * PT_COLS + tx;
            unsigned start = ty * PT_TH * WIDTH + pt_col_x0(tx);
            unsigned tw = pt_col_w(tx);
            if (pt_get(s->tiles, t) >> 21) {
                for (unsigned dy = 0; dy < PT_TH; ++dy) {
                    unsigned row = start + dy * WIDTH;
                    for (unsigned dx = 0; dx < tw; ++dx)
                        src[row + dx] = colors(out[row + dx]);
                }
            } else {
                uint32_t rgba = colors(tile_colors[t]);
                for (unsigned dy = 0; dy < PT_TH; ++dy) {
                    unsigned row = start + dy * WIDTH;
                    for (unsigned dx = 0; dx < tw; ++dx)
                        src[row + dx] = rgba;
                }
            }
        }
    }
}

/* Called under the canvas lease, before and after taking the stock graphics
 * lock. These flags describe the last copy. The witness check below still
 * has to find Material pixels before we can use the write-only path. */
static uintptr_t present_flush_target(void) {
    uint32_t root = load(&state.root);
    if (!state.pending || !state.pixels || !grant_live(root) || load(&state.repaint) ||
        load(&state.tainted) || present_need_redraw || word(STOCK_DRAW_PENDING) ||
        owner() != root || !idle())
        return 0;
    uintptr_t dst = back();
    if (!dst || present_slots[dst == present_slot_addr(1u)].flags != PT_SLOT_ANY_MAT)
        return 0;
    return dst;
}

/* The only writes to display memory are to the validated inactive slot.
 * The original presenter remains the only flipper. */
uint32_t avh_present(const void *rect) {
#ifdef AVH_VM_DISPLAY
    /* The factory framebuffer stays entirely stock under the SDL plane. */
    if (ready() && load(&state.focus))
        return stock_present(rect);
#endif
    if (!reserved())
        return stock_present(rect);
    /* The stock draw wrappers raise this flag, and stock_present only flips
     * while it is set. Material's own flush leaves it clear until a complete
     * frame passes the checks below, so a rejected frame never flips. */
    uint32_t task = load(&state.flush_task);
    int requested = task && task == word(CURRENT_TASK);
    if (requested)
        store(&state.flush_task, 0u);
    int direct = !word(STOCK_DRAW_PENDING);
    /* Nothing was drawn, so stock neither flips nor changes a slot. */
    if (direct && !requested)
        return stock_present(rect);
    uint32_t epoch = __atomic_add_fetch(&present_epoch, 1u, __ATOMIC_ACQ_REL);
    uintptr_t dst;
    uint32_t root;
    if (direct) {
        if (!enter())
            return 1u;
        dst = present_flush_target();
        if (!dst || dst != state.flush_dst) {
            /* A priority window can disappear again before the next UP.
             * Retire this grant even if Home is back by the next drain. */
            if (back() != state.flush_dst || owner_continuity(0) != load(&state.root)) {
                store(&state.visible, 0u);
                store(&state.lost, 1u);
            }
            leave();
            return 1u;
        }
        root = load(&state.root);
    } else {
        uint32_t cur_slot = word(0xa031de14u);

        /* Reconcile unobserved rotations away from any previously saved slot. */
        if ((present_slots[0].flags & PT_SLOT_SAVED) || (present_slots[1].flags & PT_SLOT_SAVED))
            present_sync_tainted();

        /* If BACK_SLOT requires settlement for the active scanout/format and either
         * has a saved arena, an unresolved redraw request, or Material is not
         * eligible to present, settle it first (incl. disabled/bypass/lost/!focus). */
        if (present_slot_needs_settle(cur_slot) &&
            ((present_slots[cur_slot].flags & PT_SLOT_SAVED) || present_need_redraw || !ready() ||
             load(&state.bypass) || load(&state.lost) || !load(&state.focus))) {
            return present_settle_slot(cur_slot, rect, 0, 0);
        }

        if (!ready() || load(&state.bypass))
            return stock_present(rect);

        if (!enter()) {
            store(&state.visible, 0u);
            uint32_t r = owner_continuity(0);
            uint32_t f = load(&state.focus);
            int keep = 0;
            if (f && r && r == load(&state.root) && back()) {
                if (load(&state.pressed))
                    store(&state.cancel, 1u);
                store(&state.repaint, 1u);
                keep = 1;
            } else if (f) {
                store(&state.lost, 1u);
            }
            cur_slot = word(0xa031de14u);
            if (present_slot_needs_settle(cur_slot))
                return present_settle_slot(cur_slot, rect, 0, keep);
            return stock_present(rect);
        }

        dst = back();
        root = owner_continuity(0);
        uint32_t focus = load(&state.focus);
        if (load(&state.disabled) || load(&state.bypass) || load(&state.lost) || !dst || !root ||
            root != load(&state.root) || !focus || !state.pixels) {
            if (focus)
                store(&state.lost, 1u);
            store(&state.visible, 0u);
            cur_slot = word(0xa031de14u);
            if (present_slot_needs_settle(cur_slot))
                return present_settle_slot(cur_slot, rect, 1, 0);
            present_sync_tainted();
            present_draw_pioneer_return_button(dst);
            leave();
            return stock_present(rect);
        }

        if (!idle()) {
            if (load(&state.pressed))
                store(&state.cancel, 1u);
            store(&state.repaint, 1u);
            store(&state.visible, 0u);
            cur_slot = word(0xa031de14u);
            if (present_slot_needs_settle(cur_slot))
                return present_settle_slot(cur_slot, rect, 1, 1);
            leave();
            return stock_present(rect);
        }
    }

    /* Save the previous BACK_SLOT in the leased canvas only if it might
     * contain a clean stock frame. Always replace the tile metadata. */
    uint32_t copy_began = stock_tick();
    uint32_t *src = (uint32_t *)state.pixels;
    uint32_t *tile_colors = (uint32_t *)(uintptr_t)(STACK_TOP - PT_TILES * sizeof(uint32_t));
    volatile uint32_t *out = (volatile uint32_t *)dst;
    uint32_t slot = (dst == 0xa9baeee0u) ? 1u : 0u;
    struct present_slot_meta *s = &present_slots[slot];
    uint32_t prior_flags = s->flags & PT_SLOT_ANY_MAT;
    int compact_now = present_is_compact_crop();
    /* Once a frame has been shown, stock only draws its covered Home here.
     * Overwrite it. If this frame is lost, stock has to redraw the slot. The
     * first frame of a grant keeps a copy for an immediate handback. */
    int write_only = (!direct && load(&state.ever_visible)) ||
                     ((prior_flags & PT_SLOT_MAT_ALL) && present_has_witness(s, prior_flags, out));
    if (!present_shown || epoch != present_shown + 1u)
        present_damage_all();
    const uint16_t (*stale)[4] = present_whole;
    if (direct && write_only && dst == present_next &&
        present_kept(s, out, present_stale[slot], epoch))
        stale = present_stale[slot];
    /* A descriptor switch or accelerator restart during the probes must
     * leave both the old metadata and the new owner's pixels untouched. */
    if ((prior_flags & PT_SLOT_MAT_ALL) && (back() != dst || !idle() ||
        (direct && (owner() != root || word(STOCK_DRAW_PENDING))))) {
        store(&state.lost, 1u);
        store(&state.visible, 0u);
        leave();
        return 1u;
    }
    if (direct && !write_only) {
        leave();
        return 1u;
    }
    int prev_clean_vis = !write_only;
    int prev_clean_gut_lo = 1;
    int prev_clean_gut_hi = 1;
    uint32_t h1 = PT_FNV_OFFSET, h2 = PT_SEED;
    uint16_t nonu_lo = 0u, nonu_hi = 0u;

    /* Clear any stale SAVED flag on the other slot since state.arena is reused. */
    present_slots[1u - slot].flags &= ~PT_SLOT_SAVED;

    unsigned tiles = PT_TILES;
    if (write_only) {
        tiles = present_copy(s, dst, src, stale);
    } else {
        /* This swaps the canvas and the slot, and the swap back reads pixels
         * that stock may have changed since. */
        present_damage_all();
        for (unsigned ty = 0; ty < PT_ROWS; ++ty) {
            int in_lo = (ty < PT_HALF_ROWS);
            int prior_vis = (prior_flags & (in_lo ? PT_SLOT_MAT_LO : PT_SLOT_MAT_HI)) != 0u;
            int prior_gut = (prior_flags & (in_lo ? PT_SLOT_GUTTER_LO : PT_SLOT_GUTTER_HI)) != 0u;
            for (unsigned tx = 0u; tx < PT_COLS; ++tx) {
                unsigned x0 = pt_col_x0(tx);
                unsigned tw = pt_col_w(tx);
                unsigned t = ty * PT_COLS + tx;
                int is_gutter = (tx == 0u || tx == PT_COLS - 1u);
                uint32_t th = PT_FNV_OFFSET ^ (t * PT_SEED);
                unsigned tile_base = ty * PT_TH * WIDTH + x0;
                uint32_t first = colors(src[tile_base]);
                uint32_t nonu = 0u;
                /* Only mixed visible matches can veto a restore. Gutters
                 * also need exact uniform matches for a later wide scanout. */
                uint32_t old_stored = pt_get(s->tiles, t);
                int check_prior = is_gutter ? prior_gut : prior_vis && prev_clean_vis && (old_stored >> 21);
                if (check_prior) {
                    /* Consume the first volatile pixel exactly once. */
                    uint32_t old_first = out[tile_base];
                    uint32_t old_th = (th ^ old_first) * PT_FNV_PRIME;
                    uint32_t old_nonu = 0u;
                    src[tile_base] = old_first;
                    out[tile_base] = first;
                    th = (th ^ first) * PT_FNV_PRIME;
                    h1 = (h1 ^ first) * PT_FNV_PRIME;
                    h2 = ((h2 << 5) ^ (h2 >> 27) ^ first) * PT_FRAME_PRIME;
                    for (unsigned dy = 0u; dy < PT_TH; ++dy) {
                        unsigned row_base = tile_base + dy * WIDTH;
                        for (unsigned dx = (dy == 0); dx < tw; ++dx) {
                            unsigned idx = row_base + dx;
                            uint32_t bgra = colors(src[idx]);
                            uint32_t prev = out[idx];
                            src[idx] = prev;
                            out[idx] = bgra;
                            nonu |= (bgra != first);
                            old_nonu |= (prev != old_first);
                            th = (th ^ bgra) * PT_FNV_PRIME;
                            h1 = (h1 ^ bgra) * PT_FNV_PRIME;
                            h2 = ((h2 << 5) ^ (h2 >> 27) ^ bgra) * PT_FRAME_PRIME;
                            old_th = (old_th ^ prev) * PT_FNV_PRIME;
                        }
                    }
                    uint32_t old_val = pt_mix21(old_th) | (old_nonu << 21);
                    if (old_val == old_stored) {
                        if (is_gutter) {
                            if (in_lo)
                                prev_clean_gut_lo = 0;
                            else
                                prev_clean_gut_hi = 0;
                        } else if (old_stored >> 21) {
                            prev_clean_vis = 0;
                        }
                    }
                } else {
                    for (unsigned dy = 0u; dy < PT_TH; ++dy) {
                        unsigned row_base = tile_base + dy * WIDTH;
                        for (unsigned dx = 0u; dx < tw; ++dx) {
                            unsigned idx = row_base + dx;
                            uint32_t bgra = colors(src[idx]);
                            uint32_t prev = out[idx];
                            src[idx] = prev;
                            out[idx] = bgra;
                            nonu |= (bgra != first);
                            th = (th ^ bgra) * PT_FNV_PRIME;
                            h1 = (h1 ^ bgra) * PT_FNV_PRIME;
                            h2 = ((h2 << 5) ^ (h2 >> 27) ^ bgra) * PT_FRAME_PRIME;
                        }
                    }
                }
                uint32_t val = pt_mix21(th) | (nonu << 21);
                tile_colors[t] = first;
                pt_set(s->tiles, t, val);
                if ((val >> 21) && !is_gutter) {
                    if (in_lo)
                        ++nonu_lo;
                    else
                        ++nonu_hi;
                }
            }
        }
        s->h1 = h1;
        s->h2 = h2;
        s->nonu_lo = nonu_lo;
        s->nonu_hi = nonu_hi;
    }
    s->flags = PT_SLOT_ANY_MAT;
    __asm__ volatile("dsb sy" ::: "memory");

    if ((direct ? owner() : owner_continuity(0)) != root || back() != dst ||
        (direct && word(STOCK_DRAW_PENDING)) || load(&state.lost) || load(&state.bypass) ||
        load(&state.disabled) || !idle()) {
        store(&state.lost, 1u);
        store(&state.visible, 0u);
        /* Bounded restore ONLY if pre-copy slot held clean stock for the
         * current scanout mode and slot/idle still hold. */
        int prev_ok = prev_clean_vis && (compact_now || (prev_clean_gut_lo && prev_clean_gut_hi));
        int restore = 0;
        if (prev_ok && wait_idle(dst)) {
            for (unsigned i = 0u; i < PIXELS; ++i)
                out[i] = src[i];
            __asm__ volatile("dsb sy" ::: "memory");
            restore = (back() == dst && idle() && present_is_compact_crop() == compact_now);
        }
        if (restore) {
            s->flags = 0u;
            if (!prev_clean_gut_lo || !prev_clean_gut_hi) {
                /* Re-hash the restored gutter columns (tx=0,55) so s->tiles
                 * matches the restored pre-copy gutters if scanout later
                 * switches to 840-wide mode. */
                for (unsigned ty = 0u; ty < PT_ROWS; ++ty) {
                    int in_lo = (ty < PT_HALF_ROWS);
                    if ((in_lo && prev_clean_gut_lo) || (!in_lo && prev_clean_gut_hi))
                        continue;
                    for (unsigned g = 0u; g < 2u; ++g) {
                        unsigned tx = g ? (PT_COLS - 1u) : 0u;
                        unsigned t = ty * PT_COLS + tx;
                        unsigned x0 = pt_col_x0(tx);
                        unsigned tw = pt_col_w(tx);
                        uint32_t th = PT_FNV_OFFSET ^ (t * PT_SEED);
                        uint32_t first = 0u, nonu = 0u;
                        for (unsigned dy = 0u; dy < PT_TH; ++dy) {
                            unsigned row_base = (ty * PT_TH + dy) * WIDTH + x0;
                            for (unsigned dx = 0u; dx < tw; ++dx) {
                                uint32_t px = src[row_base + dx];
                                if (dy == 0u && dx == 0u)
                                    first = px;
                                else if (px != first)
                                    nonu = 1u;
                                th = (th ^ px) * PT_FNV_PRIME;
                            }
                        }
                        pt_set(s->tiles, t, pt_mix21(th) | (nonu << 21));
                    }
                }
                if (!prev_clean_gut_lo)
                    s->flags |= PT_SLOT_GUTTER_LO;
                if (!prev_clean_gut_hi)
                    s->flags |= PT_SLOT_GUTTER_HI;
            }
            present_need_redraw = 0u;
        } else {
            s->flags = prev_ok ? (PT_SLOT_ANY_MAT | PT_SLOT_SAVED) : PT_SLOT_ANY_MAT;
            present_need_redraw = 1u;
        }
        present_sync_tainted();
        if (!write_only)
            state.pixels = 0;
        leave();
        return restore ? stock_present(rect) : 1u;
    }

    if (direct)
        *(volatile uint32_t *)STOCK_DRAW_PENDING = 1u;
    uint32_t flip_began = stock_tick();
    uint32_t result = stock_present(rect);
    uint32_t waited = stock_tick() - flip_began;
    uintptr_t next = back();
    int flipped = (result == 1u && next && next != dst);
    int shown = flipped && owner_continuity(0) == root && !load(&state.lost) && !load(&state.bypass) &&
                !load(&state.disabled);
    if (shown) {
        if (!write_only)
            present_restore_canvas(src, out, s, tile_colors);
        shown = owner_continuity(0) == root && back() == next && !load(&state.lost) && !load(&state.bypass) &&
                !load(&state.disabled);
    }
    if (shown) {
        state.pending = 0u;
        if (requested)
            state.flush_dst = 0u;
        store(&state.repaint, 0u);
        store(&state.initial_grant_shown, 1u);
        store(&state.ever_visible, 1u);
        store(&state.visible, 1u);
        uint32_t took = stock_tick() - copy_began, worst = took / 4u;
        state.frame_copy_ms += took;
        state.frame_put_ms += took - waited;
        state.frame_wait_ms += waited;
        if (state.frames < 255u) {
            ++state.frames;
            state.frame_tiles += tiles;
            if (write_only)
                ++state.frame_direct;
            else
                ++state.frame_exchanged;
        }
        if (worst > state.frame_worst)
            state.frame_worst = (uint8_t)(worst > 255u ? 255u : worst);
        present_need_redraw = 0u;
        for (unsigned i = 0; i < DIRTY_RECTS; ++i)
            present_stale[slot][i][2] = 0u; /* empty */
        present_next = next;
        present_shown = epoch;
    } else {
        store(&state.visible, 0u);
        store(&state.lost, 1u);
        if (!write_only)
            state.pixels = 0;
        present_need_redraw = flipped ? 0u : 1u;
    }
    present_sync_tainted();
    leave();
    return result;
}
