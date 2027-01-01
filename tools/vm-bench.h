// Measurement loop for the same VBlank, stock input and SDL conversion path
// as the interactive VM. Only the SDL driver is headless. Never count a buffer
// rotation or a new generation as motion without comparing the visible pixels.
struct samples {
  unsigned n, changed, late;
  double ms[2048];
};
static int by_time(const void *a, const void *b) {
  double x = *(const double *)a, y = *(const double *)b;
  return (x > y) - (x < y);
}
static void record(struct samples *s, double ms, bool changed) {
  if (s->n >= sizeof s->ms / sizeof s->ms[0])
    abort();
  s->ms[s->n++] = ms;
  s->changed += changed;
  s->late += ms > 1000.0 / 60;
}
static void report(const char *name, struct samples *s) {
  unsigned n = s->n;
  if (!n) {
    printf("  %-20s no samples\n", name);
    return;
  }
  qsort(s->ms, n, sizeof(double), by_time);
  printf("  %-20s n=%3u changed=%3u over_budget=%3u p50=%6.2f p95=%6.2f "
         "p99=%6.2f max=%6.2f ms\n",
         name, n, s->changed, s->late, s->ms[(n - 1) / 2],
         s->ms[(n * 95 - 1) / 100], s->ms[(n * 99 - 1) / 100], s->ms[n - 1]);
}
// Coordinates are relative to the compact SDL surface, after cropping.
static bool changed_in(const unsigned char *previous, const SDL_Surface *surface,
                       unsigned x, unsigned y, unsigned w, unsigned h) {
  for (unsigned row = y; row < y + h; ++row) {
    unsigned off = (row * 800 + x) * 4;
    if (memcmp(previous + off, (const unsigned char *)surface->pixels + off,
               w * 4))
      return true;
  }
  return false;
}
// A moving rail indicator alone must never qualify as a page transition.
static bool pane_changed(const unsigned char *previous, const SDL_Surface *surface) {
  return changed_in(previous, surface, 76, 0, 800 - 76, HEIGHT);
}
static void benchmark(SDL_Window *win, SDL_Surface *surface) {
  struct samples nav = {0}, drag = {0}, touch_down = {0}, release = {0};
  const uint64_t hz = SDL_GetPerformanceFrequency();
  static unsigned char previous[800 * HEIGHT * 4];
  verify(surface->pitch == 800 * 4 && surface->h == HEIGHT &&
             present(win, surface, 20),
         "800x480 SDL benchmark surface");
  memcpy(previous, surface->pixels, sizeof previous);
  const unsigned pages[] = {1, 4, 3, 2, 0};
  unsigned before = word(state + 92), changes = 0;
  double drag_seconds = 0, max_gap = 0;
  unsigned slow_gaps = 0;
  unsigned unanswered = 0, min_nav = 24, min_settings = 24;
  // Guest time is how the firmware paces itself. It does not include the
  // host cost of emulating each instruction.
  unsigned answer_ms = 0, answer_max = 0, release_ms = 0, release_max = 0;
  unsigned drag_guest_ms = 0, longest_guest_gap = 0;
  struct samples slides = {0};
  printf("Paced 60 Hz, %s, dummy SDL. Frame time runs from scheduled input "
         "through display update, including any late start.\n",
         refresh ? "ARM UI with VM raster and display plane"
                 : "ARM UI with stock presenter");
  // A two-frame press, release, then 21 frames to see the page settle.
  // Exercise every destination, including the first cold transition.
  for (unsigned i = 0; i < 15; ++i) {
    unsigned dest = pages[i % 5], steps = 0;
    int y = 51 + 93 * (int)dest;
    uint64_t next = SDL_GetPerformanceCounter(), pressed = 0, released = 0;
    unsigned pressed_at = ticks, released_at = 0;
    for (unsigned j = 0; j < 24; ++j) {
      uint64_t start = SDL_GetPerformanceCounter();
      if (j == 0) {
        pressed = start;
        touch(true, 58, y);
      }
      if (j == 2) {
        unanswered += pressed != 0;
        pressed = 0;
        released = start;
        released_at = ticks;
        touch(false, 58, y);
      }
      advance(next_refresh());
      if (!material() || !present(win, surface, 20))
        verify(false, "Material navigation frame");
      uint64_t end = SDL_GetPerformanceCounter();
      bool changed = memcmp(previous, surface->pixels, sizeof previous) != 0;
      if (changed) {
        // A late rail highlight can arrive after release on the two-slot
        // presenter. Require visible page pixels to change for navigation.
        bool page_changed = pane_changed(previous, surface);
        if (j > 2 && !released && page_changed) {
          record(&slides, (end - next) * 1000.0 / hz, true);
          ++steps;
        }
        // Only a change inside this button counts as press feedback. A
        // ticking clock elsewhere in the frame cannot answer a touch.
        if (pressed && changed_in(previous, surface, 0, dest * 96, 76, 96)) {
          record(&touch_down, (end - pressed) * 1000.0 / hz, true);
          pressed = 0;
          answer_ms += ticks - pressed_at;
          if (ticks - pressed_at > answer_max)
            answer_max = ticks - pressed_at;
        }
        if (released && page_changed && word(state + 80) == dest) {
          record(&release, (end - released) * 1000.0 / hz, true);
          released = 0;
          release_ms += ticks - released_at;
          if (ticks - released_at > release_max)
            release_max = ticks - released_at;
        }
        memcpy(previous, surface->pixels, sizeof previous);
      }
      record(&nav, (end - next) * 1000.0 / hz, changed);
      pace(&next);
    }
    if (released || word(state + 80) != dest)
      verify(false, "Navigation release reached destination");
    if (steps < min_nav)
      min_nav = steps;
    if (dest != 1)
      continue;
    // Each drag lasts 1.6 guest seconds and commits one edit on release.
    // Use a fresh band on each pass to keep the gain away from its limits.
    int x = 128 + 54 * (int)(i / 5) * 5;
    int py = 141;
    touch(true, x, py);
    advance(next_refresh());
    if (!present(win, surface, 20))
      verify(false, "EQ press");
    memcpy(previous, surface->pixels, sizeof previous);
    uint64_t begin = SDL_GetPerformanceCounter();
    next = begin;
    uint64_t last_visible = 0;
    profiling = profile_armed;
    unsigned guest_begin = ticks, last_guest = 0;
    for (unsigned j = 0; j < 96; ++j) {
      int phase = j % 16;
      py = 141 + 8 * (4 - abs(phase - 8));
      touch(true, x, py);
      advance(next_refresh());
      if (!material() || !word(state + 32) || !present(win, surface, 20))
        verify(false, "Continuous EQ contact");
      uint64_t end = SDL_GetPerformanceCounter();
      // The active 54 px EQ band is centered at x before the 20 px crop.
      bool changed = changed_in(previous, surface, x - 27 - 20, 76, 54, 158);
      if (changed) {
        if (last_visible) {
          if (ticks - last_guest > longest_guest_gap)
            longest_guest_gap = ticks - last_guest;
          double gap = (end - last_visible) * 1000.0 / hz;
          if (gap > max_gap)
            max_gap = gap;
          slow_gaps += gap > 25.0;
        }
        last_visible = end;
        last_guest = ticks;
        memcpy(previous, surface->pixels, sizeof previous);
      }
      record(&drag, (end - next) * 1000.0 / hz, changed);
      pace(&next);
    }
    drag_seconds += (double)(SDL_GetPerformanceCounter() - begin) / hz;
    profiling = false;
    drag_guest_ms += ticks - guest_begin;
    touch(false, x, py);
    advance(400);
    if (!present(win, surface, 20))
      verify(false, "EQ release");
    memcpy(previous, surface->pixels, sizeof previous);
    changes += word(state + 92) != before;
    before = word(state + 92);
  }
  profile_report("eq-drag", drag.n);
  // Open Sound, its first settings leaf, Back twice, then Display and
  // toggle high contrast twice. Include the transition and settled frames.
  struct samples settings = {0};
  const struct {
    int x, y;
    unsigned page, detail;
  } taps[] = {{58, 423, 4, 0},  {284, 104, 4, 0}, {284, 104, 4, 1},
              {132, 39, 4, 0},  {132, 39, 4, 0},  {58, 330, 3, 0},
              {470, 348, 3, 0}, {470, 348, 3, 0}};
  uint64_t next = SDL_GetPerformanceCounter();
  for (unsigned i = 0; i < sizeof taps / sizeof *taps; ++i) {
    unsigned changed_before = settings.changed, steps = 0;
    unsigned canvas = frame()[478 * WIDTH + 810];
    for (unsigned j = 0; j < 24; ++j) {
      if (j == 0 || j == 2)
        touch(j == 0, taps[i].x, taps[i].y);
      advance(next_refresh());
      if (!material() || !present(win, surface, 20))
        verify(false, "Material settings frame");
      uint64_t end = SDL_GetPerformanceCounter();
      bool changed = memcmp(previous, surface->pixels, sizeof previous) != 0;
      if (changed) {
        if (i >= 1 && i <= 4 && j >= 2 && pane_changed(previous, surface)) {
          // Exclude the first appearance of the new page.
          if (steps++)
            record(&slides, (end - next) * 1000.0 / hz, true);
        }
        memcpy(previous, surface->pixels, sizeof previous);
      }
      record(&settings, (end - next) * 1000.0 / hz, changed);
      pace(&next);
    }
    if (i >= 1 && i <= 4 && steps <= min_settings)
      min_settings = steps ? steps - 1 : 0;
    if (word(state + 80) != taps[i].page ||
        word(state + 88) != taps[i].detail ||
        settings.changed == changed_before ||
        (i >= 6 && frame()[478 * WIDTH + 810] == canvas))
      verify(false, "Settings navigation or contrast feedback");
  }
  printf("  Minimum visible slide steps after entry: rail %u, Settings %u\n",
         min_nav, min_settings);
  report("Page movement", &slides);
  report("Settings and switch", &settings);
  report("Navigation", &nav);
  report("Down to feedback", &touch_down);
  report("Release to page", &release);
  report("EQ moves", &drag);
  printf("  EQ unique frames %.2f fps (%u/%u in %.3f s), no press feedback "
         "%u/15\n",
         drag.changed / drag_seconds, drag.changed, drag.n, drag_seconds,
         unanswered);
  printf("  Longest gap between visible EQ moves %.2f ms, %u over 25 ms\n",
         max_gap, slow_gaps);
  printf("  Guest time: EQ %.1f visible fps (%u frames in %u ms), longest "
         "gap %u ms, press to visible mean %.1f ms, slowest %u ms (%u/15), "
         "release to page mean %.1f ms, slowest %u ms (%u/15)\n",
         drag.changed * 1000.0 / drag_guest_ms, drag.changed, drag_guest_ms,
         longest_guest_gap, touch_down.n ? (double)answer_ms / touch_down.n : 0.0,
         answer_max, touch_down.n, release.n ? (double)release_ms / release.n : 0.0,
         release_max, release.n);
  verify(min_nav >= (refresh ? 8u : 2u) && min_settings >= (refresh ? 8u : 2u),
         "Every destination moved beyond its first visible frame");
  verify(changes == 3 && release.n == 15 && drag.changed > 0,
         "Three EQ edits and 15 page transitions");
  if (refresh)
    verify(!unanswered && drag.changed == drag.n,
           "Every press and every EQ move reached the SDL surface");
}
