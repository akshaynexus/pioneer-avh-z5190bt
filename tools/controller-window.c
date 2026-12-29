// SDL stays on the main thread. Only RGBA frames and pointer events cross the ABI.
#include <SDL.h>
#include "../panel/port/material_home.h"

static SDL_Window *window;
static SDL_Renderer *renderer;
static SDL_Texture *texture;

static void fail(void) {
    SDL_Log("Controller display: %s", SDL_GetError());
    exit(1);
}

void window_open(int test) {
    if (test) SDL_setenv("SDL_VIDEODRIVER", "dummy", 1);
    if (SDL_Init(SDL_INIT_VIDEO)) fail();
    window = SDL_CreateWindow("Pioneer AVH-Z5190BT · Material 07    |    R restart    Esc quit",
                              SDL_WINDOWPOS_CENTERED, SDL_WINDOWPOS_CENTERED,
                              MATERIAL_WIDTH, MATERIAL_HEIGHT, test ? SDL_WINDOW_HIDDEN : 0);
    if (!window) fail();
    renderer = test ? NULL : SDL_CreateRenderer(window, -1, SDL_RENDERER_ACCELERATED);
    if (!renderer)
        renderer = SDL_CreateRenderer(window, -1, SDL_RENDERER_SOFTWARE);
    if (!renderer) fail();
    texture = SDL_CreateTexture(renderer, SDL_PIXELFORMAT_RGBA32, SDL_TEXTUREACCESS_STREAMING,
                                MATERIAL_WIDTH, MATERIAL_HEIGHT);
    if (!texture) fail();
}

void window_frame(const uint8_t *rgba) {
    if (rgba && SDL_UpdateTexture(texture, NULL, rgba, MATERIAL_WIDTH * 4)) fail();
    if (SDL_RenderCopy(renderer, texture, NULL, NULL)) fail();
    SDL_RenderPresent(renderer);
}

// Feed the same event queue as a live mouse, including a drag on the EQ.
void window_test_events(void) {
    SDL_Event events[] = {
        {.button = {.type = SDL_MOUSEBUTTONDOWN, .button = SDL_BUTTON_LEFT, .x = 44, .y = 144}},
        {.button = {.type = SDL_MOUSEBUTTONUP, .button = SDL_BUTTON_LEFT, .x = 44, .y = 144}},
        {.button = {.type = SDL_MOUSEBUTTONDOWN, .button = SDL_BUTTON_LEFT, .x = 128, .y = 141}},
        {.motion = {.type = SDL_MOUSEMOTION, .x = 128, .y = 110}},
        {.button = {.type = SDL_MOUSEBUTTONUP, .button = SDL_BUTTON_LEFT, .x = 128, .y = 110}},
        {.button = {.type = SDL_MOUSEBUTTONDOWN, .button = SDL_BUTTON_LEFT, .x = 44, .y = 423}},
        {.button = {.type = SDL_MOUSEBUTTONUP, .button = SDL_BUTTON_LEFT, .x = 44, .y = 423}},
        {.type = SDL_QUIT},
    };
    for (size_t i = 0; i < SDL_arraysize(events); ++i)
        if (SDL_PushEvent(&events[i]) != 1) fail();
}

// Return contact (0), release (1), restart (2), or quit (-1).
int window_input(int *x, int *y) {
    static int held;
    SDL_Event e;
    while (SDL_WaitEvent(&e)) {
        if (e.type == SDL_QUIT) return -1;
        if (e.type == SDL_KEYDOWN && !e.key.repeat) {
            if (e.key.keysym.sym == SDLK_ESCAPE) return -1;
            if (e.key.keysym.sym == SDLK_r) {
                held = 0;
                return 2;
            }
        }
        if (e.type == SDL_WINDOWEVENT && e.window.event == SDL_WINDOWEVENT_EXPOSED)
            window_frame(NULL);
        if (e.type == SDL_WINDOWEVENT && e.window.event == SDL_WINDOWEVENT_FOCUS_LOST && held) {
            held = 0;
            return 1;
        }
        if (e.type == SDL_MOUSEMOTION && held) {
            int mx = e.motion.x;
            int my = e.motion.y;
            /* Coalesce queued mouse-motion events so dragging never builds a multi-second backlog. */
            SDL_Event next;
            while (SDL_PeepEvents(&next, 1, SDL_PEEKEVENT, SDL_FIRSTEVENT, SDL_LASTEVENT) > 0 &&
                   next.type == SDL_MOUSEMOTION) {
                SDL_PeepEvents(&next, 1, SDL_GETEVENT, SDL_FIRSTEVENT, SDL_LASTEVENT);
                mx = next.motion.x;
                my = next.motion.y;
            }
            *x = mx;
            *y = my;
            return 0;
        }
        if ((e.type == SDL_MOUSEBUTTONDOWN || (held && e.type == SDL_MOUSEBUTTONUP))
            && e.button.button == SDL_BUTTON_LEFT) {
            held = e.type == SDL_MOUSEBUTTONDOWN;
            *x = e.button.x;
            *y = e.button.y;
            return !held;
        }
    }
    fail();
    return -1;
}

void window_close(void) {
    SDL_DestroyTexture(texture);
    SDL_DestroyRenderer(renderer);
    SDL_DestroyWindow(window);
    SDL_Quit();
}
