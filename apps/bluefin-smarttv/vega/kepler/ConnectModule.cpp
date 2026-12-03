// SPDX-License-Identifier: GPL-3.0-only
#include <Kepler/turbomodule/KeplerTurboModule.h>
#include <Kepler/turbomodule/KeplerTurboModuleRegistration.h>
#include <Kepler/turbomodule/Promise.h>

#include <condition_variable>
#include <cstddef>
#include <cstring>
#include <functional>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>
#include <thread>
#include <utility>

extern "C" char* bluefin_vega_connect_call(
    const char* action, std::size_t actionLength, const char* text, std::size_t textLength);
extern "C" void bluefin_vega_connect_free(char*);

namespace bluefin {
namespace {
// Bounded 32 KiB mesh imports use base64 in the common command envelope.
constexpr std::size_t InputLimit = 64 * 1024;
// A full bounded grant list can coexist with a 4 MiB verified receive (base64).
constexpr std::size_t ReplyLimit = 16 * 1024 * 1024;

std::string invokeCore(const std::string& action, const std::string& text) {
    std::unique_ptr<char, decltype(&bluefin_vega_connect_free)> reply(
        bluefin_vega_connect_call(action.data(), action.size(), text.data(), text.size()),
        bluefin_vega_connect_free);
    if (!reply || ::strnlen(reply.get(), ReplyLimit + 1) > ReplyLimit) {
        throw std::runtime_error("Bluefin Connect returned an invalid response.");
    }
    return std::string(reply.get());
}

// One process-owned worker. The queue admits one waiting operation and never
// runs Rust transport, disk I/O or blocking retirement on the React thread.
class Worker {
public:
    Worker() : thread_([this] { run(); }) {}
    ~Worker() {
        {
            std::lock_guard<std::mutex> lock(mutex_);
            stopping_ = true;
        }
        changed_.notify_one();
        thread_.join();
    }

    bool enqueue(std::function<void()> work) {
        std::lock_guard<std::mutex> lock(mutex_);
        if (stopping_ || pending_) return false;
        pending_ = std::move(work);
        changed_.notify_one();
        return true;
    }

private:
    void run() {
        for (;;) {
            std::function<void()> work;
            {
                std::unique_lock<std::mutex> lock(mutex_);
                changed_.wait(lock, [this] { return stopping_ || pending_; });
                if (stopping_ && !pending_) return;
                work.swap(pending_);
            }
            work();
        }
    }
    std::mutex mutex_;
    std::condition_variable changed_;
    std::function<void()> pending_;
    bool stopping_ = false;
    std::thread thread_;
};

Worker& worker() {
    static Worker owner;
    return owner;
}
} // namespace

namespace tm = com::amazon::kepler::turbomodule;

class BluefinVegaConnect final : public tm::KeplerTurboModule {
public:
    BluefinVegaConnect() : tm::KeplerTurboModule("BluefinVegaConnect") {}

    tm::Promise invoke(std::string action, std::string text) {
        return tm::Promise([action = std::move(action), text = std::move(text)](std::shared_ptr<tm::Promise> promise) {
            if (action.size() > 32 || text.size() > InputLimit) {
                promise->reject("The Connect request is too large.");
                return;
            }
            try {
                if (!worker().enqueue([action, text, promise] {
                    try {
                        promise->resolve(invokeCore(action, text));
                    } catch (...) {
                        promise->reject("Bluefin Connect could not finish the native request.");
                    }
                })) {
                    promise->reject("Bluefin Connect is busy. Try again.");
                }
            } catch (...) {
                promise->reject("Bluefin Connect could not start the native worker.");
            }
        });
    }

    void aggregateMethods(tm::MethodAggregator<tm::KeplerTurboModule>& methods) const noexcept override {
        methods.addMethod("invoke", &BluefinVegaConnect::invoke);
    }
};
} // namespace bluefin

extern "C" __attribute__((visibility("default"))) void autoLinkKeplerTurboModulesV1() noexcept {
    KEPLER_REGISTER_TURBO_MODULE(bluefin, BluefinVegaConnect);
}
