#include <algorithm>
#include <array>
#include <cerrno>
#include <charconv>
#include <chrono>
#include <cmath>
#include <csignal>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <optional>
#include <random>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <poll.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <termios.h>
#include <unistd.h>

namespace {
constexpr std::string_view enter = "\033[?1049h\033[?25l\033[?1003h\033[?1006h\033[?1004h";
constexpr std::string_view leave = "\033[?2026l\033[?1004l\033[?1006l\033[?1003l\033[0m\033[?25h\033[?1049l";
constexpr std::string_view beginFrame = "\033[?2026h";
constexpr std::string_view endFrame = "\033[?2026l";
constexpr std::string_view hint = "ЛКМ · закрыть   Пробел · моргнуть   Q · выход";
constexpr std::string_view resizeHint = "Увеличьте окно терминала";
constexpr float pi = 3.14159265359f;
volatile std::sig_atomic_t stopping = 0;
volatile std::sig_atomic_t resized = 0;

void onSignal(int signal) {
    if (signal == SIGWINCH) resized = 1;
    else stopping = 1;
}

double timeNow() {
    return std::chrono::duration<double>(std::chrono::steady_clock::now().time_since_epoch()).count();
}

bool output(std::string_view value) {
    while (!value.empty()) {
        const auto count = ::write(STDOUT_FILENO, value.data(), value.size());
        if (count < 0 && errno == EINTR) continue;
        if (count <= 0) return false;
        value.remove_prefix(static_cast<std::size_t>(count));
    }
    return true;
}

void number(std::string& out, int value) {
    char buffer[16];
    const auto result = std::to_chars(buffer, buffer + sizeof(buffer), value);
    out.append(buffer, result.ptr);
}

void cursor(std::string& out, int row, int col) {
    out += "\033[";
    number(out, row);
    out += ';';
    number(out, col);
    out += 'H';
}

int textWidth(std::string_view text) {
    return static_cast<int>(std::count_if(text.begin(), text.end(), [](unsigned char byte) {
        return (byte & 0xc0) != 0x80;
    }));
}

struct Size {
    int rows = 24, cols = 80, pixelWidth = 0, pixelHeight = 0;
    bool operator==(const Size&) const = default;

    float aspect() const {
        if (!pixelWidth || !pixelHeight) return 0.49f;
        return std::clamp(float(pixelWidth) / cols / (float(pixelHeight) / rows), 0.36f, 0.72f);
    }
};

Size terminalSize() {
    winsize size{};
    if (::ioctl(STDIN_FILENO, TIOCGWINSZ, &size) == -1) return {};
    return {size.ws_row ? size.ws_row : 24, size.ws_col ? size.ws_col : 80,
            size.ws_xpixel, size.ws_ypixel};
}

class Terminal {
public:
    bool open() {
        if (::tcgetattr(STDIN_FILENO, &before_) != 0) return false;
        termios active = before_;
        active.c_iflag &= ~IXON;
        active.c_lflag &= ~(ICANON | ECHO);
        active.c_cc[VMIN] = 1;
        active.c_cc[VTIME] = 0;
        active.c_cc[VSUSP] = _POSIX_VDISABLE;
        if (::tcsetattr(STDIN_FILENO, TCSAFLUSH, &active) != 0) return false;
        active_ = true;
        return output(enter);
    }

    ~Terminal() {
        if (active_) {
            ::tcsetattr(STDIN_FILENO, TCSAFLUSH, &before_);
            output(leave);
        }
    }

private:
    termios before_{};
    bool active_ = false;
};

float unit(float value) { return std::clamp(value, 0.0f, 1.0f); }
float sq(float value) { return value * value; }

float smooth(float low, float high, float value) {
    const float p = unit((value - low) / (high - low));
    return p * p * (3.0f - 2.0f * p);
}

float bell(float value) {
    return std::abs(value) < 3.7f ? std::exp(-value * value) : 0.0f;
}

float lerp(float a, float b, float t) { return a + (b - a) * t; }

struct Point {
    float x = 0, y = 0;
};

struct Color { float r, g, b; };

Color mix(Color a, Color b, float t) {
    return {lerp(a.r, b.r, t), lerp(a.g, b.g, t), lerp(a.b, b.b, t)};
}

using Cell = std::uint32_t;
constexpr Cell blank = 0;

Cell ink(char glyph, Color color) {
    if (glyph == ' ') return blank;
    const auto channel = [](float value) {
        return static_cast<Cell>(std::clamp(static_cast<int>(value + 2), 0, 255) & 252);
    };
    return (channel(color.r) << 24) | (channel(color.g) << 16) | (channel(color.b) << 8)
           | static_cast<unsigned char>(glyph);
}

Cell gray(char glyph, float value) { return ink(glyph, {value, value, value}); }

Cell dim(Cell cell, int opacity) {
    if (!cell || opacity >= 24) return cell;
    const auto scale = [opacity](Cell channel) { return (channel * opacity / 24) & 252; };
    return (scale(cell >> 24) << 24) | (scale((cell >> 16) & 255) << 16)
           | (scale((cell >> 8) & 255) << 8) | (cell & 255);
}

// Ink density changes as well as RGB, so the artwork stays visibly typographic.
char tonal(float value) {
    constexpr std::string_view ramp = " .'\",:^;!+=oxX%#M@";
    return ramp[static_cast<std::size_t>(unit(value) * (ramp.size() - 1) + 0.5f)];
}

char stroke(float dx, float dy) {
    if (std::abs(dy) < 0.34f * std::abs(dx)) return '-';
    if (std::abs(dx) < 0.32f * std::abs(dy)) return '|';
    return dx * dy > 0 ? '\\' : '/';
}

void setInk(std::string& out, Cell color) {
    out += "\033[38;2;";
    number(out, static_cast<int>(color >> 24));
    out += ';';
    number(out, static_cast<int>((color >> 16) & 255));
    out += ';';
    number(out, static_cast<int>((color >> 8) & 255));
    out += 'm';
}

class Screen {
public:
    void resize(Size size) {
        size_ = size;
        frame_.assign(size.rows * size.cols, blank);
        previous_ = frame_;
        owners_.assign(frame_.size(), 0);
        clear_ = true;
    }

    void begin() {
        std::fill(frame_.begin(), frame_.end(), blank);
        std::fill(owners_.begin(), owners_.end(), 0);
    }

    int index(int col, int row) const {
        if (col < 1 || col > size_.cols || row < 1 || row >= size_.rows) return -1;
        return (row - 1) * size_.cols + col - 1;
    }

    void put(int index, Cell pixel, unsigned owner, bool behind = false) {
        if (index < 0 || pixel == blank || (behind && frame_[index] != blank)) return;
        frame_[index] = pixel;
        owners_[index] = owner;
    }

    unsigned owner(int col, int row) const {
        const int cell = index(col, row);
        return cell >= 0 ? owners_[cell] : 0;
    }

    bool present(bool ready) {
        out_.assign(beginFrame);
        if (clear_) {
            out_ += "\033[0m\033[2J";
            const auto text = ready ? hint : resizeHint;
            const int width = textWidth(text);
            if (width < size_.cols && (!ready || size_.rows >= 12)) {
                cursor(out_, ready ? size_.rows : (size_.rows + 1) / 2, (size_.cols - width) / 2 + 1);
                setInk(out_, gray('.', 131));
                out_ += text;
            }
            clear_ = false;
        }

        int previousIndex = -2;
        Cell previousColor = 0xffffffff;
        for (int i = 0; i < static_cast<int>(frame_.size()); ++i) {
            const Cell pixel = frame_[i];
            if (previous_[i] == pixel) continue;
            if (i != previousIndex + 1 || i % size_.cols == 0) {
                cursor(out_, i / size_.cols + 1, i % size_.cols + 1);
            }
            const Cell color = pixel & 0xffffff00;
            if (pixel != blank && color != previousColor) {
                setInk(out_, color);
                previousColor = color;
            }
            out_ += pixel == blank ? ' ' : static_cast<char>(pixel & 255);
            previousIndex = i;
        }
        frame_.swap(previous_);
        if (out_.size() == beginFrame.size()) return true;
        out_ += endFrame;
        return output(out_);
    }

private:
    Size size_;
    bool clear_ = true;
    std::vector<Cell> frame_, previous_;
    std::vector<unsigned> owners_;
    std::string out_;
};

struct Iris {
    Color dark;
    Color light;
};

constexpr std::array irisColors{
    Iris{{91, 26, 28}, {248, 112, 83}},
    Iris{{96, 48, 13}, {254, 190, 89}},
    Iris{{20, 68, 64}, {113, 224, 198}},
    Iris{{35, 56, 108}, {130, 182, 250}},
    Iris{{68, 38, 105}, {195, 145, 244}},
    Iris{{53, 59, 63}, {205, 220, 222}},
};

enum class Pupil { round, verticalSlit, horizontalSlit };

struct Shape {
    float top, bottom, tilt, radius, phase;
    int mirror;
    Pupil pupil;
};

float pupilContour(Pupil pupil, float dx, float dy, float opening) {
    switch (pupil) {
    case Pupil::verticalSlit: {
        // The sides taper towards the pointed ends of a feline pupil.
        const float width = lerp(0.46f, 0.26f, smooth(0.0f, opening, std::abs(dy)));
        return std::hypot(dx / width, dy * 0.89f);
    }
    case Pupil::horizontalSlit: {
        // A fourth-power contour gives the horizontal pupil rounded corners.
        const float x = dx / 1.17f;
        const float y = dy / 0.42f;
        return std::sqrt(std::sqrt(sq(x * x) + sq(y * y)));
    }
    case Pupil::round:
        return std::hypot(dx * 1.025f, dy * 0.98f);
    }
    return 0.0f;
}

float satelliteRadius(const Shape& shape, const Size& size) {
    const float openingRows = lerp(3.4f, 5.5f, smooth(24.0f, 47.0f, float(size.rows)));
    return std::max(8.5f, openingRows / ((shape.top + shape.bottom) * size.aspect()));
}

struct Opening { float curve, top, bottom, seam; };

struct Spot {
    int index;
    Point p;
    float grain, light, veins;
    Opening opening;
    Cell open;
};

struct Lash { float x, reach, sweep; bool bottom; };

struct Pose {
    int x = 0, y = 0, lid = 0, pupil = 0, opacity = 0;
    bool operator==(const Pose&) const = default;
};

float blinkAt(double elapsed) {
    if (elapsed < 0) return 0;
    if (elapsed < 0.10) return smooth(0.0f, 0.10f, static_cast<float>(elapsed));
    return 1.0f - smooth(0.15f, 0.41f, static_cast<float>(elapsed));
}

struct Random {
    std::mt19937 engine{std::random_device{}()};
    float between(float a, float b) { return std::uniform_real_distribution<float>(a, b)(engine); }
    unsigned index(unsigned size) { return std::uniform_int_distribution<unsigned>(0, size - 1)(engine); }
};

class Eye {
public:
    Eye(unsigned id_, Shape shape, Iris iris, double now, Random& rng)
        : id(id_), born(now), expires(now + rng.between(97, 174)), blink(now + rng.between(3.5f, 11.0f)),
          shape_(shape), color_(iris), cosine_(std::cos(shape.tilt)), sine_(std::sin(shape.tilt)),
          seed_(rng.engine()) {
        const int upperCount = id == 1 ? 32 : 14;
        const int lowerCount = id == 1 ? 17 : 6;
        for (int i = 0; i < upperCount + lowerCount; ++i) {
            const bool bottom = i >= upperCount;
            const int count = bottom ? lowerCount : upperCount;
            const int lash = bottom ? i - upperCount : i;
            const float x = -0.92f + 1.80f * lash / (count - 1) + rng.between(-0.018f, 0.018f);
            const float length = rng.between(0.052f, 0.178f) * (bottom ? 0.66f : 1.0f);
            lashes_.push_back({x, length, length * (0.38f * x + 0.075f), bottom});
        }
    }

    void place(Point center, float radius, const Size& size, const Screen& screen) {
        center_ = center;
        radius_ = radius;
        aspect_ = size.aspect();
        rx = radius * (1.02f + 0.14f * std::abs(sine_));
        ry = radius * aspect_ * (std::max(shape_.top, shape_.bottom) + 0.16f + 0.77f * std::abs(sine_));
        step_ = std::min(0.144f, 0.44f / (radius * aspect_));
        spots_.clear();
        previousPose_ = {};
        cached_.clear();
        lashPixels_.clear();

        const float reach = std::max(shape_.top, shape_.bottom) + 0.41f;
        const float width = radius * (1.12f * cosine_ + reach * std::abs(sine_));
        const float height = radius * aspect_ * (reach * cosine_ + 1.12f * std::abs(sine_));
        for (int row = std::max(1, static_cast<int>(center.y - height));
             row <= std::min(size.rows - 1, static_cast<int>(center.y + height + 1)); ++row) {
            for (int col = std::max(1, static_cast<int>(center.x - width));
                 col <= std::min(size.cols, static_cast<int>(center.x + width + 1)); ++col) {
                const Point p = local({float(col), float(row)});
                if (std::abs(p.x) >= 1.016f) continue;
                const Opening o = opening(p.x);
                if (p.y < o.top - 0.34f || p.y > o.bottom + 0.24f) continue;

                // Static grain is anchored to the eye instead of regenerating every frame.
                std::uint32_t noise = (std::uint32_t(row) * 227983u ^ std::uint32_t(col) * 2654435761u) + seed_;
                noise ^= noise >> 15;
                noise *= 3266489917u;
                const float grain = (noise >> 24) / 255.0f - 0.5f;
                const float nx = (p.x * shape_.mirror * cosine_ - p.y * sine_) * 0.86f;
                const float ny = (p.y * cosine_ + p.x * shape_.mirror * sine_) * 1.52f;
                const float nz = std::sqrt(std::max(0.0f, 1.0f - nx * nx - ny * ny));
                const float light = unit(0.85f * nz - 0.44f * nx - 0.52f * ny);
                const float side = std::abs(p.x);
                const float root = 0.058f * std::sin(9.0f * p.x + shape_.phase)
                                   + 0.019f * std::sin(32.0f * p.x + 0.7f);
                const float fork = (1.0f - side) * 0.56f;
                const float veins = smooth(0.34f, 0.85f, side) * (
                    bell((p.y - root) / 0.029f)
                    + 0.82f * bell((p.y - root + fork) / 0.022f)
                    + 0.67f * bell((p.y - root - 0.83f * fork - 0.027f * std::sin(17 * p.x)) / 0.023f)
                    + 0.39f * bell((p.y - root + 1.67f * fork) / 0.022f)
                );
                Spot spot{screen.index(col, row), p, grain, light, veins, o, blank};
                spot.open = monochrome(spot, p.y - o.top, o.bottom - p.y, 0.0f);
                spots_.push_back(spot);
            }
        }
        cached_.resize(spots_.size());
    }

    Point center() const { return center_; }
    float radius() const { return radius_; }
    float detailRadius(const Size& size) const { return satelliteRadius(shape_, size); }

    Point local(Point screen) const {
        const float x = (screen.x - center_.x) / radius_;
        const float y = (screen.y - center_.y) / (radius_ * aspect_);
        return {(x * cosine_ + y * sine_) * shape_.mirror, y * cosine_ - x * sine_};
    }

    bool overlaps(Point center, float width, float height) const {
        return sq((center.x - center_.x) / (width + rx + 2.0f))
               + sq((center.y - center_.y) / (height + ry + 1.1f)) < 1.0f;
    }

    void dismiss(double now) {
        if (closed < 0) closed = now;
    }

    bool expired(double now) const { return closed >= 0 && now - closed >= 0.87; }

    void draw(Screen& screen, double now, double dt, std::optional<Point> pointer, float stare, Random& rng) {
        const bool main = id == 1;
        const float age = static_cast<float>(now - born);
        const float phase = shape_.phase;
        Point look{0.105f * std::sin(age * 0.71f + phase) + 0.045f * std::sin(age * 1.92f + phase),
                   -0.033f + 0.049f * std::sin(age * 0.91f + phase)};
        float attention = 0;
        if (pointer) {
            const Point target = local(*pointer);
            attention = main ? 1.0f : std::max(stare, 1.0f - smooth(0.52f, 2.18f, std::hypot(target.x, target.y)));
            look.x = lerp(look.x, (main ? 0.381f : 0.286f) * std::tanh(target.x * 1.52f), attention);
            look.y = lerp(look.y, -0.029f + (main ? 0.168f : 0.126f) * std::tanh(target.y * 2.23f), attention);
        }
        const float twitch = bell((std::fmod(age + phase, 7.6f) - 5.5f) / 0.10f);
        look.x += 0.025f * twitch * std::sin(age * 78.0f);
        const float spring = 1.0f - std::exp(-static_cast<float>(dt) * (main ? 13.6f : 7.0f + 9.0f * attention));
        gaze_.x = lerp(gaze_.x, look.x, spring);
        gaze_.y = lerp(gaze_.y, look.y, spring);

        float lid = blinkAt(now - blink);
        if (now >= blink + 0.41) {
            if (!secondBlink_ && rng.index(9) == 0) {
                secondBlink_ = true;
                blink = now + 0.12;
            } else {
                secondBlink_ = false;
                blink = now + rng.between(main ? 3.4f : 3.8f, main ? 8.2f : 13.0f);
            }
        }
        float opacity = 1;
        if (!main) {
            lid = std::max(lid, 1.0f - smooth(0.17f, 2.7f, age));
            opacity = smooth(0.0f, 1.30f, age);
            if (closed >= 0) {
                const auto dying = static_cast<float>(now - closed);
                lid = std::max(lid, smooth(0.0f, 0.20f, dying));
                opacity *= 1.0f - smooth(0.18f, 0.87f, dying);
            }
        }
        const float pupil = (main ? 0.635f : 0.715f + 0.066f * std::sin(phase))
                            + 0.068f * std::sin(age * 1.47f + phase)
                            + 0.029f * std::sin(age * 3.85f)
                            - (main ? 0.027f : 0.105f) * attention;
        const Pose pose{static_cast<int>(std::lround(gaze_.x * 127.0f)),
                        static_cast<int>(std::lround(gaze_.y * 127.0f)),
                        static_cast<int>(std::lround(lid * 64.0f)),
                        static_cast<int>(std::lround(pupil * 58.0f)),
                        static_cast<int>(std::lround(opacity * 24.0f))};
        if (!pose.opacity) return;
        if (pose != previousPose_) refresh(pose, screen);
        for (std::size_t i = 0; i < spots_.size(); ++i) screen.put(spots_[i].index, cached_[i], id);
        for (const auto& [cell, pixel] : lashPixels_) screen.put(cell, pixel, id, true);
    }

    unsigned id;
    double born, expires, blink;
    double closed = -1;
    float rx = 0, ry = 0;

private:
    Opening opening(float x) const {
        const float curve = std::pow(std::max(0.0f, 1.0f - x * x), 0.67f);
        const float axis = 0.010f - 0.061f * x + 0.021f * curve * std::sin(x * 5.0f + shape_.phase);
        return {curve, axis - shape_.top * curve * (1.0f + 0.13f * x),
                axis + shape_.bottom * curve * (1.0f - 0.14f * x), axis + 0.186f * curve};
    }

    Cell monochrome(const Spot& s, float top, float bottom, float lid) const {
        const float depth = std::min(top, bottom);
        const float curve = s.opening.curve;
        if (curve == 0.0f) return blank;
        const float shadow = 0.15f + 0.85f * smooth(-0.004f, 0.191f, top);
        const float wet = bell((bottom - 0.042f) / (0.020f + 0.25f * step_));
        if (depth > step_ * 0.34f && lid < 0.985f) {
            const float side = smooth(0.54f, 0.98f, std::abs(s.p.x));
            const float duct = 1.0f - smooth(-0.993f, -0.818f, s.p.x);
            const float sphere = id == 1 ? 0.32f + 0.75f * s.light : 0.44f + 0.63f * s.light;
            const float value = unit(sphere * shadow - 0.21f * side - 0.39f * unit(s.veins)
                                     - 0.12f * duct + 0.17f * wet + 0.09f * s.grain);
            const float luminance = 44.0f + 194.0f * value;
            const float hatch = std::sin(89.0f * s.p.x + 57.0f * s.p.y + 0.9f * s.grain);
            char glyph = tonal(0.26f + 0.63f * value + (id == 1 ? 0.14f : 0.075f) * s.grain + 0.028f * hatch);
            if (s.veins > 0.56f && s.grain > -0.22f) {
                glyph = stroke(1.0f, 0.60f * std::cos(s.p.x * 11.3f + shape_.phase));
            }
            if (wet > 0.91f && s.light > 0.60f && s.grain > 0.16f) glyph = '=';
            return gray(glyph, luminance);
        }

        const bool upper = top < bottom;
        const float distance = -depth;
        const float crinkle = 0.013f * std::sin(33.0f * s.p.x + shape_.phase) + 0.010f * s.grain;
        const float edge = bell(distance / (0.016f + step_ * 0.76f));
        const float fold = upper ? 0.107f + 0.043f * lid : 0.075f;
        const float ridge = bell((distance - fold * curve - crinkle) / 0.045f);
        const float ditch = bell((distance - 1.34f * fold * curve) / 0.023f);
        const float echoes = bell((distance - (0.132f + fold) * curve - crinkle) / 0.040f);
        const float value = unit(curve * ((id == 1 ? 0.55f : 0.65f) * edge
                                        + 0.22f * ridge - 0.11f * ditch + 0.13f * echoes));
        if (value < 0.074f) return blank;
        const float luminance = (25.0f + value * (upper ? 146.0f : 192.0f)) * (0.76f + 0.39f * s.light);
        if (edge > 0.69f && value > 0.28f) {
            const float slope = s.p.x * (upper ? 1.04f : -0.87f);
            return gray(stroke(cosine_ * shape_.mirror, sine_ * shape_.mirror + slope), luminance);
        }
        return gray(tonal(value * 0.79f + 0.075f * s.grain), luminance);
    }

    Cell iris(const Spot& s, Point gaze, float pupil, float dx, float dy, float r, float top, float bottom) const {
        const float angle = std::atan2(dy, dx);
        const float phase = shape_.phase;
        const float fiber = unit(0.53f + 0.20f * std::sin(46.0f * angle + 8.2f * r + phase)
                                 + 0.13f * std::sin(77.0f * angle - 11.0f * r)
                                 + 0.11f * std::sin(29.0f * angle + 5.3f * std::sin(12.0f * r))
                                 + 0.19f * s.grain);
        const float collar = bell((r - 0.73f - 0.026f * std::sin(17.0f * angle)) / 0.080f);
        const float rim = smooth(0.823f, 1.016f, r);
        const float lidShadow = 0.32f + 0.68f * smooth(-0.009f, 0.17f, top);
        const float pigment = unit((0.91f * fiber + 0.45f * collar) * (1.0f - 0.59f * rim));
        Color color = mix(color_.dark, color_.light, pigment);
        color = mix({18, 18, 18}, color, (0.59f + 0.41f * s.light) * lidShadow * (1.0f - 0.51f * rim));

        const float pupilOpen = shape_.pupil == Pupil::round ? pupil : std::clamp(pupil, 0.61f, 0.77f);
        const float pupilR = pupilContour(shape_.pupil, dx, dy, pupilOpen);
        const float penumbra = 0.062f + step_ * 0.31f;
        const float dark = 1.0f - smooth(pupilOpen - penumbra, pupilOpen + penumbra, pupilR);
        const float insideIris = (1.0f - rim) * smooth(pupilOpen, pupilOpen + 0.092f, pupilR)
                                 * (1.0f - smooth(pupilOpen + 0.20f, pupilOpen + 0.37f, pupilR));
        const float collarLight = insideIris * lidShadow * (shape_.pupil == Pupil::round ? 0.40f : 0.62f);
        color = mix(color, color_.light, collarLight);
        color = mix(color, mix({15, 15, 15}, color_.dark, 0.055f), dark * 0.97f);

        // Reflections sit on the curved cornea and slide less than the iris.
        const float sx = dx + gaze.x * 0.39f;
        const float sy = dy + gaze.y * 0.47f;
        const float highlightY = shape_.pupil == Pupil::horizontalSlit ? 0.49f : 0.310f;
        const float first = bell((sx + 0.28f) / (0.120f + step_ * 0.51f))
                            * bell((sy + highlightY) / (0.147f + step_ * 0.43f));
        const float second = bell((sx - 0.214f) / (0.081f + step_ * 0.28f))
                             * bell((sy + highlightY - 0.066f) / (0.111f + step_ * 0.37f));
        const float arc = bell((std::hypot(sx * 0.94f, sy) - 0.63f) / 0.077f)
                          * smooth(0.18f, 0.63f, sy) * smooth(0.008f, 0.105f, bottom);
        const float reflection = unit((1.47f * first + 0.89f * second + 0.23f * arc) * lidShadow);
        color = mix(color, {251, 251, 251}, reflection);
        if (reflection > 0.27f) return ink(reflection >= 0.77f ? '@' : '*', color);
        if (dark > 0.87f) return ink(s.grain > 0.04f ? '%' : '@', color);
        if (collarLight > 0.34f) return ink(fiber > 0.58f ? 'X' : 'o', color);
        if (rim < 0.84f && dark < 0.27f && fiber > 0.59f) {
            const float px = dx * cosine_ * shape_.mirror - dy * sine_;
            const float py = dy * cosine_ + dx * sine_ * shape_.mirror;
            return ink(stroke(px, py), color);
        }
        return ink(tonal(0.34f + 0.61f * pigment - 0.15f * rim - 0.20f * dark), color);
    }

    void refresh(Pose pose, const Screen& screen) {
        const bool lashesChanged = pose.lid != previousPose_.lid || pose.opacity != previousPose_.opacity;
        previousPose_ = pose;
        const float lid = pose.lid / 64.0f;
        const Point gaze{pose.x / 127.0f, pose.y / 127.0f};
        const float pupil = pose.pupil / 58.0f;
        const float scaleY = 1.0f / shape_.radius;
        const float scaleX = scaleY / (1.0f - 0.38f * std::abs(gaze.x));

        for (std::size_t i = 0; i < spots_.size(); ++i) {
            const Spot& s = spots_[i];
            const float top = s.p.y - lerp(s.opening.top, s.opening.seam, lid);
            const float bottom = lerp(s.opening.bottom, s.opening.seam, lid) - s.p.y;
            const float dx = (s.p.x - gaze.x) * scaleX;
            const float dy = (s.p.y - gaze.y) * scaleY;
            const float r2 = dx * dx + dy * dy;
            Cell pixel = s.open;
            if (lid < 0.985f && std::min(top, bottom) > step_ * 0.34f && r2 < 1.010f) {
                pixel = iris(s, gaze, pupil, dx, dy, std::sqrt(r2), top, bottom);
            } else if (pose.lid) {
                pixel = monochrome(s, top, bottom, lid);
            }
            cached_[i] = dim(pixel, pose.opacity);
        }

        if (!lashesChanged) return;
        lashPixels_.clear();
        if (radius_ < 8.2f) return;
        for (const auto& lash : lashes_) {
            const Opening o = opening(lash.x);
            const float y = lerp(lash.bottom ? o.bottom : o.top, o.seam, lid);
            for (float t : {0.36f, 0.61f, 0.84f, 1.0f}) {
                const float dxLocal = lash.sweep * (t + 0.89f * t * t);
                const float dyLocal = (lash.bottom ? 1.0f : -1.0f) * lash.reach * t * (1.0f - 0.27f * t)
                                      * (1.0f - 0.56f * lid);
                const float x = (lash.x + dxLocal) * shape_.mirror;
                const float ly = y + dyLocal;
                const int col = static_cast<int>(std::lround(center_.x + radius_ * (x * cosine_ - ly * sine_)));
                const int row = static_cast<int>(std::lround(center_.y + radius_ * aspect_ * (ly * cosine_ + x * sine_)));
                const int cell = screen.index(col, row);
                if (cell < 0) continue;
                const char glyph = t > 0.90f ? (lash.bottom ? ',' : '\'') : stroke(
                    dxLocal * cosine_ * shape_.mirror - dyLocal * sine_,
                    dyLocal * cosine_ + dxLocal * sine_ * shape_.mirror);
                lashPixels_.emplace_back(cell, dim(gray(glyph, (lash.bottom ? 91.0f : 110.0f) - 35.0f * t),
                                                   pose.opacity));
            }
        }
    }

    Shape shape_;
    Iris color_;
    float cosine_, sine_;
    std::uint32_t seed_;
    bool secondBlink_ = false;
    float radius_ = 1, aspect_ = 0.49f, step_ = 0.02f;
    Point center_, gaze_;
    Pose previousPose_{};
    std::vector<Spot> spots_;
    std::vector<Lash> lashes_;
    std::vector<Cell> cached_;
    std::vector<std::pair<int, Cell>> lashPixels_;
};

class Scene {
public:
    Scene(Size size, double now)
        : main_(1, {0.448f, 0.317f, -0.047f, 0.371f, 2.33f, 1, Pupil::round}, irisColors[0], now, rng_),
          lastFrame_(now), nextSpawn_(now + 7.5), watchAt_(now + 21.0) {
        resize(size);
    }

    void resize(Size size) {
        size_ = size;
        screen_.resize(size);
        ready_ = size.rows >= 9 && size.cols >= 27;
        if (!ready_) return;

        const float aspect = size.aspect();
        const float relativeWidth = lerp(0.265f, 0.347f, smooth(24.0f, 49.0f, float(size.rows)));
        const float radius = std::min({size.cols * relativeWidth, (size.rows - 2) / (2.22f * aspect), 76.0f});
        main_.place({(size.cols + 1) / 2.0f, (size.rows - 0.65f) / 2.0f}, radius, size, screen_);
        if (layout_) {
            const float sx = float(size.cols) / layout_->cols;
            const float sy = float(size.rows) / layout_->rows;
            const auto scaledRadius = [scale = std::min(sx, sy), radius](const Eye& eye) {
                return std::min(eye.radius() * scale, radius * 0.88f);
            };
            std::erase_if(eyes_, [&](const Eye& eye) {
                return scaledRadius(eye) < eye.detailRadius(size) * 0.97f;
            });
            for (auto& eye : eyes_) {
                const Point point = eye.center();
                eye.place({(point.x - 0.5f) * sx + 0.5f, (point.y - 0.5f) * sy + 0.5f},
                          scaledRadius(eye), size, screen_);
            }
        }
        layout_ = size;
        capacity_ = std::clamp((size.rows - 2) * (size.cols - 2) / 500, 1, 12);
    }

    const Size& size() const { return size_; }

    void click(int col, int row, double now) {
        const unsigned owner = screen_.owner(col, row);
        if (owner == 1) blink(now);
        if (owner <= 1) return;
        for (auto& eye : eyes_) {
            if (eye.id != owner) continue;
            eye.dismiss(now);
            nextSpawn_ = std::max(nextSpawn_, now + 8.0);
            return;
        }
    }

    void blink(double now) { main_.blink = now; }

    bool animating(double now) const {
        if (!ready_) return false;
        if (now >= main_.blink && now < main_.blink + 0.44) return true;
        return std::any_of(eyes_.begin(), eyes_.end(), [now](const Eye& eye) {
            return now - eye.born < 2.8 || eye.closed >= 0 || (now >= eye.blink && now < eye.blink + 0.44);
        });
    }

    bool frame(double now, std::optional<Point> pointer) {
        screen_.begin();
        const double dt = std::clamp(now - lastFrame_, 0.0, 0.55);
        lastFrame_ = now;
        if (ready_) {
            std::erase_if(eyes_, [now](const Eye& eye) { return eye.expired(now); });
            if (now >= nextSpawn_ && static_cast<int>(eyes_.size()) < capacity_) {
                nextSpawn_ = now + (spawn(now) ? rng_.between(11.0f, 19.0f) : 3.0f);
            }
            if (now > watchAt_ + 2.35) watchAt_ = now + rng_.between(22.0f, 39.0f);
            const float watchAge = static_cast<float>(now - watchAt_);
            const float stare = smooth(0.0f, 0.18f, watchAge) * (1.0f - smooth(0.81f, 2.20f, watchAge));
            for (auto& eye : eyes_) {
                if (now >= eye.expires) eye.dismiss(now);
                eye.draw(screen_, now, dt, pointer, stare, rng_);
            }
            main_.draw(screen_, now, dt, pointer, 1.0f, rng_);
        }
        return screen_.present(ready_);
    }

private:
    bool spawn(double now) {
        const Shape shape{rng_.between(0.37f, 0.48f), rng_.between(0.27f, 0.37f),
                          rng_.between(-0.38f, 0.38f), rng_.between(0.393f, 0.456f),
                          rng_.between(0.0f, 2.0f * pi), rng_.index(2) ? 1 : -1, pupilOrder_[pupilIndex_]};
        const float aspect = size_.aspect();
        const float smallest = satelliteRadius(shape, size_);
        const float largest = std::max(smallest, std::min({size_.cols * 0.205f,
                                                          size_.rows / (3.39f * aspect), 30.0f}));
        const float preferred = rng_.between(smallest, largest);
        const float turn = std::abs(std::sin(shape.tilt));
        for (int attempt = 0; attempt < 80; ++attempt) {
            const float radius = lerp(preferred, smallest, smooth(12.0f, 62.0f, float(attempt)));
            const float rx = radius * (1.07f + 0.16f * turn);
            const float ry = radius * aspect * (std::max(shape.top, shape.bottom) + 0.205f + 0.83f * turn);
            if (size_.cols < rx * 2 + 2 || size_.rows < ry * 2 + 3) continue;
            const Point center{rng_.between(rx + 1, size_.cols - rx),
                               rng_.between(ry + 1, size_.rows - ry - 1.3f)};
            if (main_.overlaps(center, rx, ry) ||
                std::any_of(eyes_.begin(), eyes_.end(), [center, rx, ry](const Eye& eye) {
                    return eye.overlaps(center, rx, ry);
                })) continue;
            eyes_.emplace_back(nextId_++, shape, irisColors[rng_.index(irisColors.size())], now, rng_);
            eyes_.back().place(center, radius, size_, screen_);
            if (++pupilIndex_ == pupilOrder_.size()) {
                pupilIndex_ = 0;
                std::shuffle(pupilOrder_.begin(), pupilOrder_.end(), rng_.engine);
            }
            return true;
        }
        return false;
    }

    Random rng_;
    Screen screen_;
    Size size_;
    std::optional<Size> layout_;
    Eye main_;
    std::vector<Eye> eyes_;
    std::array<Pupil, 3> pupilOrder_{Pupil::verticalSlit, Pupil::horizontalSlit, Pupil::round};
    std::size_t pupilIndex_ = 0;
    bool ready_ = false;
    unsigned nextId_ = 2;
    int capacity_ = 0;
    double lastFrame_, nextSpawn_, watchAt_;
};

bool integer(std::string_view& input, int& value) {
    const auto offset = input.find_first_not_of(" \t\r\n");
    if (offset == input.npos) return false;
    input.remove_prefix(offset);
    const auto result = std::from_chars(input.data(), input.data() + input.size(), value);
    if (result.ec != std::errc{}) return false;
    input.remove_prefix(static_cast<std::size_t>(result.ptr - input.data()));
    return true;
}

bool separator(std::string_view& input, char expected) {
    const auto offset = input.find_first_not_of(" \t\r\n");
    if (offset == input.npos || input[offset] != expected) return false;
    input.remove_prefix(offset + 1);
    return true;
}

class Input {
public:
    bool feed(std::string_view data, double now, Scene& scene) {
        buffer_ += data;
        std::size_t offset = 0;
        while (offset < buffer_.size()) {
            std::string_view bytes(buffer_.data() + offset, buffer_.size() - offset);
            if (bytes.front() != '\033') {
                const char key = bytes.front();
                if (key == 'q' || key == 'Q' || key == '\004') return false;
                if (key == ' ') scene.blink(now);
                ++offset;
            } else if (bytes.size() == 1) {
                break;
            } else if (bytes[1] == '[') {
                std::size_t end = 2;
                while (end < bytes.size() && (bytes[end] < '@' || bytes[end] > '~')) ++end;
                if (end == bytes.size() && bytes.size() < 64) break;
                if (end == bytes.size()) {
                    offset += end;
                    continue;
                }
                handle(bytes.substr(2, end - 1), now, scene);
                offset += end + 1;
            } else if (bytes[1] == 'O') {
                if (bytes.size() < 3) break;
                offset += 3;
            } else {
                offset += 2;
            }
            waiting_ = -1;
        }
        buffer_.erase(0, offset);
        if (buffer_.empty()) waiting_ = -1;
        if (!buffer_.empty() && waiting_ < 0) waiting_ = now;
        if (waiting_ >= 0 && now - waiting_ > 0.075) {
            if (buffer_ == "\033") return false;
            buffer_.clear();
            waiting_ = -1;
        }
        return true;
    }

    bool focused = true;
    std::optional<Point> pointer;
    double moved = -1e12;

private:
    void handle(std::string_view sequence, double now, Scene& scene) {
        if (sequence == "I") focused = true;
        if (sequence == "O") {
            focused = false;
            pointer.reset();
        }
        if (sequence.size() < 5 || sequence.front() != '<') return;
        const char kind = sequence.back();
        if (kind != 'M' && kind != 'm') return;
        sequence.remove_prefix(1);
        int button, col, row;
        if (!integer(sequence, button) || !separator(sequence, ';') ||
            !integer(sequence, col) || !separator(sequence, ';') || !integer(sequence, row)) return;
        pointer = Point{float(col), float(row)};
        moved = now;
        if (kind == 'M' && button == 0) scene.click(col, row, now);
    }

    std::string buffer_;
    double waiting_ = -1;
};

class Desktop {
public:
    Desktop() {
        const char* runtime = std::getenv("XDG_RUNTIME_DIR");
        const char* instance = std::getenv("HYPRLAND_INSTANCE_SIGNATURE");
        const char* term = std::getenv("TERM");
        const bool kitty = std::getenv("KITTY_WINDOW_ID") || (term && std::string_view(term) == "xterm-kitty");
        if (!runtime || !instance || !kitty || std::getenv("TMUX") || std::getenv("STY")) return;
        const std::string path = std::string(runtime) + "/hypr/" + instance + "/.socket.sock";
        if (path.size() >= sizeof(address_.sun_path) || ::access(path.c_str(), F_OK) != 0) return;
        address_.sun_family = AF_UNIX;
        std::memcpy(address_.sun_path, path.c_str(), path.size() + 1);
        title_ = "Символьный глаз · " + std::to_string(::getpid());
        output("\033[22;0t\033]2;" + title_ + "\033\\");
    }

    ~Desktop() {
        if (!title_.empty()) output("\033[23;0t");
    }

    std::optional<Point> position(double now, const Size& size, bool focused) {
        if (title_.empty()) return std::nullopt;
        if (now >= nextLookup_) {
            auto bounds = windowBounds();
            bounds_ = bounds;
            nextLookup_ = now + (bounds ? 2.4 : 0.7);
            nextCursor_ = now;
        }
        if (!bounds_) return std::nullopt;
        if (now >= nextCursor_) {
            nextCursor_ = now + (focused ? 0.082 : 0.19);
            const std::string body = query("j/cursorpos");
            auto x = field(body, "x");
            auto y = field(body, "y");
            int px, py;
            if (integer(x, px) && integer(y, py)) cursor_ = Point{float(px), float(py)};
            else cursor_.reset();
        }
        if (!cursor_) return std::nullopt;
        return Point{0.5f + (cursor_->x - bounds_->origin.x) * size.cols / bounds_->size.x,
                     0.5f + (cursor_->y - bounds_->origin.y) * size.rows / bounds_->size.y};
    }

    void remeasure() { nextLookup_ = 0; }

private:
    struct Bounds { Point origin, size; };

    std::string query(std::string_view request) const {
        const int fd = ::socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
        if (fd < 0) return {};
        const timeval timeout{0, 13000};
        ::setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout));
        ::setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &timeout, sizeof(timeout));

        std::string body;
        if (::connect(fd, reinterpret_cast<const sockaddr*>(&address_), sizeof(address_)) == 0 &&
            ::send(fd, request.data(), request.size(), MSG_NOSIGNAL) == static_cast<ssize_t>(request.size())) {
            char bytes[4096];
            ssize_t count;
            while ((count = ::recv(fd, bytes, sizeof(bytes), 0)) > 0) body.append(bytes, count);
        }
        ::close(fd);
        return body;
    }

    static std::string_view field(std::string_view object, std::string_view key) {
        const std::string quoted = "\"" + std::string(key) + "\"";
        const auto start = object.find(quoted);
        if (start == object.npos) return {};
        const auto colon = object.find(':', start + quoted.size());
        return colon == object.npos ? std::string_view{} : object.substr(colon + 1);
    }

    static std::optional<Point> array(std::string_view fieldValue) {
        int x, y;
        if (!separator(fieldValue, '[') || !integer(fieldValue, x) ||
            !separator(fieldValue, ',') || !integer(fieldValue, y)) return std::nullopt;
        return Point{float(x), float(y)};
    }

    std::optional<Bounds> windowBounds() const {
        const std::string clients = query("j/clients");
        const auto title = clients.find("\"" + title_ + "\"");
        if (title == clients.npos) return std::nullopt;
        const auto start = clients.rfind("\"address\":", title);
        if (start == clients.npos) return std::nullopt;
        const auto end = clients.find("\"address\":", title);
        // Our title is unique and contains no characters escaped by the compositor.
        const auto object = std::string_view(clients).substr(start, end == clients.npos ? end : end - start);
        const auto origin = array(field(object, "at"));
        const auto size = array(field(object, "size"));
        if (!origin || !size || size->x <= 0 || size->y <= 0) return std::nullopt;
        return Bounds{*origin, *size};
    }

    sockaddr_un address_{};
    std::string title_;
    std::optional<Bounds> bounds_;
    std::optional<Point> cursor_;
    double nextLookup_ = 0, nextCursor_ = 0;
};

bool same(std::optional<Point> a, std::optional<Point> b) {
    if (!a || !b) return a.has_value() == b.has_value();
    return std::abs(a->x - b->x) < 0.16f && std::abs(a->y - b->y) < 0.16f;
}

int run() {
    if (!::isatty(STDIN_FILENO) || !::isatty(STDOUT_FILENO)) {
        std::fputs("Запустите программу в интерактивном терминале.\n", stderr);
        return 1;
    }

    struct sigaction action{};
    action.sa_handler = onSignal;
    ::sigemptyset(&action.sa_mask);
    for (int sig : {SIGWINCH, SIGINT, SIGTERM, SIGHUP}) ::sigaction(sig, &action, nullptr);
    ::signal(SIGPIPE, SIG_IGN);

    Terminal terminal;
    if (!terminal.open()) return 1;
    Desktop desktop;
    Input input;
    double nextFrame = timeNow();
    double lastFrame = nextFrame - 1.0;
    double nextSizeCheck = nextFrame + 0.70;
    Scene scene(terminalSize(), nextFrame);
    std::optional<Point> previous;
    double desktopMoved = -1e12;

    while (!stopping) {
        const double before = timeNow();
        pollfd fd{STDIN_FILENO, POLLIN, 0};
        const int timeout = static_cast<int>(std::ceil(std::max(0.0, nextFrame - before) * 1000.0));
        const int ready = ::poll(&fd, 1, timeout);
        if (ready < 0 && errno != EINTR) break;
        if (stopping || (fd.revents & (POLLHUP | POLLERR | POLLNVAL))) break;

        const double now = timeNow();
        std::string_view data;
        char bytes[1024];
        if (ready > 0 && (fd.revents & POLLIN)) {
            const auto received = ::read(STDIN_FILENO, bytes, sizeof(bytes));
            if (received <= 0) break;
            data = std::string_view(bytes, received);
        }
        if (!input.feed(data, now, scene)) break;
        if (resized || now >= nextSizeCheck) {
            resized = 0;
            nextSizeCheck = now + 0.70;
            const Size size = terminalSize();
            if (!(scene.size() == size)) {
                scene.resize(size);
                desktop.remeasure();
                input.pointer.reset();
                nextFrame = now;
            }
        }

        const bool freshInput = !data.empty() && (input.moved == now || data.find(' ') != data.npos);
        if (freshInput) {
            const double minPeriod = input.focused ? 1.0 / 30.0 : 1.0 / 14.0;
            nextFrame = std::min(nextFrame, std::max(now, lastFrame + minPeriod));
        }
        if (now < nextFrame) continue;
        const auto global = desktop.position(now, scene.size(), input.focused);
        std::optional<Point> pointer = input.pointer ? input.pointer : global;
        if (global && now - input.moved >= 0.15 &&
            (global->x < 1 || global->x > scene.size().cols ||
             global->y < 1 || global->y > scene.size().rows)) pointer = global;
        if (!same(pointer, previous)) {
            desktopMoved = now;
            previous = pointer;
        }
        if (!scene.frame(now, pointer)) break;
        lastFrame = now;

        const bool moving = now - std::max(input.moved, desktopMoved) <= 0.25;
        const double fps = input.focused
            ? (moving || scene.animating(now) ? 30.0 : 10.0)
            : (moving || scene.animating(now) ? 14.0 : 6.0);
        nextFrame = now + 1.0 / fps;
    }
    return 0;
}
} // namespace

int main() {
    return run();
}
