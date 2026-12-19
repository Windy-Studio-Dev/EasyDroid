// EasyDroid host-only gfxstream post replication harness.
//
// Launches a small Win32 window, initializes gfxstream's software stack
// (FrameBuffer + post worker + DisplayGl) exactly like the crosvm GPU device
// does for a windowed display, creates a color buffer, and posts it repeatedly.
// No Android VM, no virtio-gpu and no guest libs are involved.
//
// Build target: easydroid_post_harness (gfxstream host CMakeLists.txt)
// Usage:
//   easydroid_post_harness.exe [frames=60]
// Env:
//   EASYDROID_POST_MODE=skip|swap_only|clear_swap|draw_no_swap|full
//   EASYDROID_HARNESS_WIDTH / HEIGHT
//   EASYDROID_HARNESS_DRAW=1   draw a solid color through an emulated EGL context
//   EASYDROID_HARNESS_INTERVAL_MS

#include <chrono>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <string>
#include <thread>
#include <vector>

#include "host/frame_buffer.h"
#include "host/gl/emulated_egl_window_surface.h"
#include "host/render_thread_info.h"
#include "OpenGLESDispatch/OpenGLDispatchLoader.h"
#include "OpenGLESDispatch/GLESv2Dispatch.h"
#include "gfxstream/host/features.h"
#include "gfxstream/host/gfxstream_format.h"
#include "gfxstream/host/renderer_operations.h"
#include "gfxstream/host/testing/OSWindow.h"
#include "gfxstream/system/System.h"
#include "render-utils/render_api_platform_types.h"

using gfxstream::host::FrameBuffer;
using gfxstream::host::FeatureSet;
using gfxstream::host::RenderThreadInfo;

namespace {

int envInt(const char* name, int fallback) {
    const char* value = std::getenv(name);
    if (!value || !*value) return fallback;
    char* end = nullptr;
    long parsed = std::strtol(value, &end, 10);
    if (end == value || parsed <= 0) return fallback;
    return static_cast<int>(parsed);
}

void logLine(const char* format, ...) {
    va_list args;
    va_start(args, format);
    std::fprintf(stderr, "[harness] ");
    std::vfprintf(stderr, format, args);
    std::fprintf(stderr, "\n");
    std::fflush(stderr);
    va_end(args);
}

}  // namespace

int main(int argc, char** argv) {
    const int width = envInt("EASYDROID_HARNESS_WIDTH", 1280);
    const int height = envInt("EASYDROID_HARNESS_HEIGHT", 720);
    int frameCount = envInt("EASYDROID_HARNESS_FRAMES", 60);
    if (argc > 1) {
        char* end = nullptr;
        long argFrames = std::strtol(argv[1], &end, 10);
        if (end != argv[1] && argFrames > 0) frameCount = static_cast<int>(argFrames);
    }
    const int intervalMs = envInt("EASYDROID_HARNESS_INTERVAL_MS", 16);
    const bool drawColor = std::getenv("EASYDROID_HARNESS_DRAW") != nullptr &&
                           std::strcmp(std::getenv("EASYDROID_HARNESS_DRAW"), "1") == 0;
    const bool fillBytes = std::getenv("EASYDROID_HARNESS_FILL_BYTES") != nullptr &&
                           std::strcmp(std::getenv("EASYDROID_HARNESS_FILL_BYTES"), "1") == 0;
    const char* mode = std::getenv("EASYDROID_POST_MODE");

    logLine("start size=%dx%d posts=%d drawColor=%d mode=%s", width, height, frameCount,
            drawColor ? 1 : 0, mode ? mode : "full");

    // Match the crosvm gfxstream host configuration: EGL on EGL (ANGLE on
    // Windows), host GPU renderer. No Vulkan is needed for this harness.
    gfxstream::host::set_gfxstream_renderer(SELECTED_RENDERER_HOST);
    gfxstream::host::gl::LazyLoadedEGLDispatch::get();
    gfxstream::host::gl::LazyLoadedGLESv2Dispatch::get();

    std::unique_ptr<OSWindow> window(CreateOSWindow());
    if (!window || !window->initialize("EasyDroid gfxstream post harness", width, height)) {
        logLine("failed to create OS window");
        return 2;
    }
    window->setVisible(true);
    window->messageLoop();

    FeatureSet features = {};
    features.EglOnEgl.setEnabled(true);
    if (!FrameBuffer::initialize(width, height, features, true)) {
        logLine("FrameBuffer::initialize failed");
        return 3;
    }
    FrameBuffer::waitUntilInitialized();
    FrameBuffer* fb = FrameBuffer::getFB();
    logLine("FrameBuffer initialized fb=%p", (void*)fb);
    if (!fb) return 4;

    fb->setupSubWindow(
        (FBNativeWindowType)(uintptr_t)window->getFramebufferNativeWindow(),
        100, 100, width, height, width, height, window->getDevicePixelRatio(), 0, false, false);
    window->messageLoop();

    RenderThreadInfo* renderThreadInfo = new RenderThreadInfo();
    renderThreadInfo->initGl(fb->getEmulationGl());

    if (std::getenv("EASYDROID_HARNESS_SLOW_BLIT") != nullptr) {
        fb->disableFastBlitForTesting();
        logLine("fast blit disabled for harness (before color buffer creation)");
    }
    unsigned int colorBuffer = fb->createColorBuffer(
        width, height, gfxstream::host::GfxstreamFormat::R8G8B8A8_UNORM);
    logLine("created color buffer %u", colorBuffer);
    if (!colorBuffer) return 5;

    if (fillBytes) {
        std::vector<unsigned char> pixels((size_t)width * height * 4);
        for (size_t i = 0; i < pixels.size(); i += 4) {
            pixels[i + 0] = 0x1a;
            pixels[i + 1] = 0x59;
            pixels[i + 2] = 0xcc;
            pixels[i + 3] = 0xff;
        }
        bool updated = fb->updateColorBuffer(colorBuffer, 0, 0, width, height,
                                             gfxstream::host::GfxstreamFormat::R8G8B8A8_UNORM,
                                             pixels.data());
        logLine("updateColorBuffer blue -> %d", updated ? 1 : 0);
        unsigned char readback[4] = {};
        fb->readColorBuffer(colorBuffer, width / 2, height / 2, 1, 1,
                            gfxstream::host::GfxstreamFormat::R8G8B8A8_UNORM, readback, 4);
        logLine("readback center = %02x%02x%02x%02x", readback[0], readback[1], readback[2],
                readback[3]);
    }

    unsigned int context = 0;
    unsigned int surface = 0;
    if (drawColor) {
        context = fb->createEmulatedEglContext(0, 0, gfxstream::host::gl::GLESApi_3_0);
        surface = fb->createEmulatedEglWindowSurface(0, width, height);
        logLine("draw context=%u surface=%u", context, surface);
        if (context && surface) {
            fb->bindContext(context, surface, surface);
            fb->setEmulatedEglWindowSurfaceColorBuffer(surface, colorBuffer);
            auto* gl = gfxstream::host::gl::LazyLoadedGLESv2Dispatch::get();
            if (gl) {
                gl->glBindFramebuffer(GL_FRAMEBUFFER, 0);
                gl->glViewport(0, 0, width, height);
                gl->glClearColor(0.10f, 0.35f, 0.80f, 1.0f);
                gl->glClear(GL_COLOR_BUFFER_BIT);
                gl->glFinish();
                GLint vp[4] = {0, 0, 0, 0};
                gl->glGetIntegerv(GL_VIEWPORT, vp);
                unsigned char preflush[4] = {};
                gl->glReadPixels(width / 2, height / 2, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE,
                                 preflush);
                logLine("after clear: viewport=%d,%d,%d,%d pixel=%02x%02x%02x%02x err=0x%x",
                        vp[0], vp[1], vp[2], vp[3], preflush[0], preflush[1], preflush[2],
                        preflush[3], (unsigned)gl->glGetError());
            }
            fb->flushEmulatedEglWindowSurfaceColorBuffer(surface);
            unsigned char readback[4] = {};
            fb->readColorBuffer(colorBuffer, width / 2, height / 2, 1, 1,
                                gfxstream::host::GfxstreamFormat::R8G8B8A8_UNORM, readback, 4);
            logLine("drawColor readback center = %02x%02x%02x%02x", readback[0], readback[1],
                    readback[2], readback[3]);
            fb->bindContext(0, 0, 0);
        }
    }

    for (int i = 0; i < frameCount; ++i) {
        if (!fb->post(colorBuffer)) {
            logLine("post %d returned false", i);
        }
        window->messageLoop();
        if ((i + 1) % 10 == 0 || i + 1 == frameCount) {
            logLine("posted %d/%d", i + 1, frameCount);
        }
        std::this_thread::sleep_for(std::chrono::milliseconds(intervalMs));
    }

    logLine("POSTS_DONE count=%d", frameCount);
    // Exit without FrameBuffer::finalize(): the diagnostic goal is to see
    // whether posting itself crashes, and teardown is not under test.
    return 0;
}
