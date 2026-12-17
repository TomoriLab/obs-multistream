#include <obs-module.h>
#include <obs-frontend-api.h>
#include <QAction>
#include <QApplication>
#include <QIconEngine>
#include <QLinearGradient>
#include <QPainter>
#include <QPainterPath>
#include <QTextLayout>
#include <QStyleHints>
#include <QStyleOptionFrame>
#if QT_VERSION >= QT_VERSION_CHECK(6, 10, 0)
#include <QAccessibilityHints>
#endif
#include <QCheckBox>
#include <QDialog>
#include <QDialogButtonBox>
#include <QHash>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLabel>
#include <QLineEdit>
#include <QKeyEvent>
#include <QPointer>
#include <QPushButton>
#include <QScrollArea>
#include <QSet>
#include <QTimer>
#include <QVBoxLayout>
#include <algorithm>
#include <cmath>
#include <memory>

extern "C" const char *oms_tr(const char *key) noexcept;
extern "C" void oms_event(int) noexcept;
extern "C" void oms_tick() noexcept;
extern "C" void oms_action(const char *, bool, uint64_t, uint64_t, uint64_t) noexcept;
extern "C" void oms_key_reply(uint64_t, int, const char *, const char *) noexcept;
extern "C" void oms_detach() noexcept;

namespace
{
constexpr char dock_id[] = "obs-multistream-control";
QPointer<QWidget> main_window, dock;
QPointer<QTimer> timer;
QPointer<QAction> settings_menu, stop_menu;
QVBoxLayout *rows = nullptr;
class Readout;
Readout *notice = nullptr, *totals = nullptr, *empty = nullptr;
QPointer<QPushButton> settings_control, stop_control;
bool attached = false;
uint64_t generation = 0;

QString translated(const char *key)
{
    return QString::fromUtf8(oms_tr(key));
}

enum class Symbol { Routes, Broadcast, Settings, Start, Stop, Cancel, Emergency, Reveal, Lock, Forget, Check, Info };

// Draw Fluent-inspired vector icons in a 20x20 logical grid scaled into target.
void draw_symbol(QPainter &painter, Symbol symbol, QRectF target, const QColor &ink)
{
    if (target.width() <= 0.0 || target.height() <= 0.0) {
        return;
    }

    painter.save();
    painter.setRenderHint(QPainter::Antialiasing, true);

    // Fit a square 20x20 coordinate space centered inside target to preserve aspect ratio.
    const qreal side = (target.width() < target.height()) ? target.width() : target.height();
    const qreal scale = side / 20.0;
    painter.translate(target.center().x() - side * 0.5, target.center().y() - side * 0.5);
    painter.scale(scale, scale);

    const QPen stroke(QBrush(ink), 1.6, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin);
    QPainterPath stroked;
    QPainterPath filled;
    const auto add_line = [&](qreal x1, qreal y1, qreal x2, qreal y2) {
        stroked.moveTo(x1, y1);
        stroked.lineTo(x2, y2);
    };

    switch (symbol) {
    case Symbol::Routes:
        // The three output paths share a single input.
        for (int y : {4, 10, 16}) {
            stroked.moveTo(3.5, 10);
            stroked.cubicTo(10, 10, 8.5, y, 16.5, y);
            filled.addEllipse(QPointF(16.5, y), 1.85, 1.85);
        }
        filled.addEllipse(QPointF(3.5, 10), 2.15, 2.15);
        break;
    case Symbol::Broadcast: {
        // Draw a center emitter dot flanked by inner and outer wave arc pairs.
        filled.addEllipse(QPointF(10.0, 10.0), 1.6, 1.6);
        struct ArcPair {
            qreal radius;
            qreal half_angle;
        };
        constexpr ArcPair pairs[] = {{4.4, 45.0}, {7.6, 50.0}};
        for (const auto &pair : pairs) {
            const QRectF box(10.0 - pair.radius, 10.0 - pair.radius, pair.radius * 2.0, pair.radius * 2.0);
            stroked.arcMoveTo(box, -pair.half_angle);
            stroked.arcTo(box, -pair.half_angle, pair.half_angle * 2.0);
            stroked.arcMoveTo(box, 180.0 - pair.half_angle);
            stroked.arcTo(box, 180.0 - pair.half_angle, pair.half_angle * 2.0);
        }
        break;
    }
    case Symbol::Settings: {
        // Split tracks around hollow knobs so the icon stays background-independent.
        struct SliderRow {
            qreal y;
            qreal knob_x;
        };
        constexpr SliderRow rows[] = {{4.5, 7.0}, {10.0, 13.0}, {15.5, 8.5}};
        constexpr qreal radius = 1.7;
        for (const auto &row : rows) {
            add_line(2.5, row.y, row.knob_x - radius, row.y);
            add_line(row.knob_x + radius, row.y, 17.5, row.y);
            stroked.addEllipse(QPointF(row.knob_x, row.y), radius, radius);
        }
        break;
    }
    case Symbol::Start:
        // Use quadratic corner rounding for an optically centered filled play triangle.
        filled.moveTo(5.0, 4.8);
        filled.quadTo(5.0, 3.0, 6.55, 3.92);
        filled.lineTo(15.25, 9.08);
        filled.quadTo(16.8, 10.0, 15.25, 10.92);
        filled.lineTo(6.55, 16.08);
        filled.quadTo(5.0, 17.0, 5.0, 15.2);
        filled.closeSubpath();
        break;
    case Symbol::Stop:
        filled.addRoundedRect(QRectF(4.5, 4.5, 11.0, 11.0), 2.4, 2.4);
        break;
    case Symbol::Cancel:
        add_line(4.5, 4.5, 15.5, 15.5);
        add_line(15.5, 4.5, 4.5, 15.5);
        break;
    case Symbol::Emergency: {
        // Frame a solid stop square inside a regular octagon for immediate hazard recognition.
        constexpr QPointF vertices[] = {{6.7, 2.0},   {13.3, 2.0}, {18.0, 6.7}, {18.0, 13.3},
                                        {13.3, 18.0}, {6.7, 18.0}, {2.0, 13.3}, {2.0, 6.7}};
        stroked.moveTo(vertices[0]);
        for (int index = 1; index < 8; ++index) {
            stroked.lineTo(vertices[index]);
        }
        stroked.closeSubpath();
        filled.addRoundedRect(QRectF(7.2, 7.2, 5.6, 5.6), 1.1, 1.1);
        break;
    }
    case Symbol::Reveal:
        stroked.moveTo(2.0, 10.0);
        stroked.cubicTo(5.2, 3.6, 14.8, 3.6, 18.0, 10.0);
        stroked.cubicTo(14.8, 16.4, 5.2, 16.4, 2.0, 10.0);
        stroked.closeSubpath();
        stroked.addEllipse(QPointF(10.0, 10.0), 2.2, 2.2);
        break;
    case Symbol::Lock:
        stroked.addRoundedRect(QRectF(4.0, 9.0, 12.0, 8.5), 2.0, 2.0);
        stroked.moveTo(6.8, 9.0);
        stroked.lineTo(6.8, 5.7);
        stroked.arcTo(QRectF(6.8, 2.5, 6.4, 6.4), 180.0, -180.0);
        stroked.lineTo(13.2, 9.0);
        filled.addEllipse(QPointF(10.0, 13.25), 1.2, 1.2);
        break;
    case Symbol::Forget:
        add_line(3.5, 5.5, 16.5, 5.5);
        stroked.moveTo(7.5, 5.5);
        stroked.lineTo(7.5, 3.4);
        stroked.lineTo(12.5, 3.4);
        stroked.lineTo(12.5, 5.5);
        stroked.moveTo(5.2, 5.5);
        stroked.lineTo(6.0, 16.0);
        stroked.quadTo(6.1, 17.5, 7.6, 17.5);
        stroked.lineTo(12.4, 17.5);
        stroked.quadTo(13.9, 17.5, 14.0, 16.0);
        stroked.lineTo(14.8, 5.5);
        add_line(8.5, 9.0, 8.5, 14.2);
        add_line(11.5, 9.0, 11.5, 14.2);
        break;
    case Symbol::Check:
        stroked.moveTo(3.5, 10.5);
        stroked.lineTo(7.8, 14.8);
        stroked.lineTo(16.5, 5.5);
        break;
    case Symbol::Info:
        stroked.addEllipse(QPointF(10.0, 10.0), 7.8, 7.8);
        add_line(10.0, 9.2, 10.0, 14.0);
        filled.addEllipse(QPointF(10.0, 6.1), 1.0, 1.0);
        break;
    }

    if (!filled.isEmpty()) {
        painter.setPen(Qt::NoPen);
        painter.setBrush(QBrush(ink));
        painter.drawPath(filled);
    }
    if (!stroked.isEmpty()) {
        painter.setPen(stroke);
        painter.setBrush(Qt::NoBrush);
        painter.drawPath(stroked);
    }
    painter.restore();
}

// Resolve colors from the current OBS palette at paint time. A theme change never touches
// the host's stylesheet, and opaque content avoids compositing the live preview.
enum class Tone { Text, Secondary, Accent, Live, Waiting, Danger };

QColor mix(const QColor &background, const QColor &ink, qreal amount)
{
    const auto channel = [amount](int a, int b) { return qRound(a + (b - a) * amount); };
    return {channel(background.red(), ink.red()), channel(background.green(), ink.green()),
            channel(background.blue(), ink.blue())};
}

double luminance(const QColor &color)
{
    const auto linear = [](double v) { return v <= 0.04045 ? v / 12.92 : std::pow((v + 0.055) / 1.055, 2.4); };
    return 0.2126 * linear(color.redF()) + 0.7152 * linear(color.greenF()) + 0.0722 * linear(color.blueF());
}

double contrast(const QColor &left, const QColor &right)
{
    const double a = luminance(left) + .05, b = luminance(right) + .05;
    return std::max(a, b) / std::min(a, b);
}

// Keep the host's hue, darkening or lightening only as far as necessary for legibility.
QColor readable(QColor ink, const QColor &background, double minimum = 4.5)
{
    if (contrast(ink, background) >= minimum)
        return ink;
    const QColor edge = luminance(background) > .179 ? Qt::black : Qt::white;
    double low = 0, high = 1;
    for (int i = 0; i < 8; ++i) {
        const double weight = (low + high) / 2;
        if (contrast(mix(ink, edge, weight), background) < minimum)
            low = weight;
        else
            high = weight;
    }
    return mix(ink, edge, high);
}

bool high_contrast(const QPalette &palette)
{
#if QT_VERSION >= QT_VERSION_CHECK(6, 10, 0)
    if (const auto *hints = QGuiApplication::styleHints()->accessibility();
        hints && hints->contrastPreference() == Qt::ContrastPreference::HighContrast)
        return true;
#endif
    // Older Qt releases do not expose accessibility hints. Respect a monochrome palette.
    return contrast(palette.window().color(), palette.windowText().color()) > 20.9;
}

QColor tone(const QPalette &palette, Tone role)
{
    const QColor surface = palette.window().color();
    const QColor text = readable(palette.windowText().color(), surface);
    if (role == Tone::Text || (role != Tone::Accent && high_contrast(palette)))
        return text;
    const bool dark = luminance(surface) < .179;
    QColor preferred = palette.highlight().color();
    switch (role) {
    case Tone::Secondary:
        preferred = mix(surface, text, dark ? .72 : .70);
        break;
    case Tone::Live:
        preferred = QColor(dark ? 0x58dbac : 0x007452);
        break;
    case Tone::Waiting:
        preferred = QColor(dark ? 0xffc66c : 0x965400);
        break;
    case Tone::Danger:
        preferred = QColor(dark ? 0xff929b : 0xb42332);
        break;
    default:
        break;
    }
    return readable(preferred, surface);
}

class VectorIcon final : public QIconEngine
{
    Symbol symbol;

  public:
    explicit VectorIcon(Symbol value) : symbol(value) {}
    QIconEngine *clone() const override { return new VectorIcon(symbol); }
    void paint(QPainter *painter, const QRect &rect, QIcon::Mode, QIcon::State) override
    {
        draw_symbol(*painter, symbol, rect, painter->pen().color());
    }
};

// Paint only our push buttons. Native focus traversal, shortcuts and accessibility remain Qt's.
class DockButton final : public QPushButton
{
    Symbol symbol;
    bool keyboard_focus = false;

    int icon_size() const { return symbol == Symbol::Settings ? 18 : std::clamp(fontMetrics().height(), 16, 22); }

  public:
    DockButton(QWidget *owner, const QString &id, const QString &title, Symbol value)
        : QPushButton(title, owner), symbol(value)
    {
        setObjectName(id);
        setAccessibleName(title);
        setIcon(QIcon(new VectorIcon(value)));
        setAutoDefault(false);
        setAutoRepeat(false);
        setMinimumHeight(32);
        setFocusPolicy(Qt::StrongFocus);
        if (symbol == Symbol::Emergency) {
            QSizePolicy policy(QSizePolicy::Ignored, QSizePolicy::Preferred);
            policy.setHeightForWidth(true);
            setSizePolicy(policy);
        } else {
            setSizePolicy(QSizePolicy::Minimum, QSizePolicy::Fixed);
        }
        setAttribute(Qt::WA_Hover);
        setCursor(Qt::PointingHandCursor);
        QFont emphasis;
        emphasis.setWeight(QFont::DemiBold);
        setFont(emphasis);
    }

    void set_symbol(Symbol next)
    {
        if (next == symbol)
            return;
        symbol = next;
        setIcon(QIcon(new VectorIcon(next)));
        updateGeometry();
    }

    QSize sizeHint() const override
    {
        const auto fm = fontMetrics();
        int width = fm.horizontalAdvance(text());
        if (symbol == Symbol::Start || symbol == Symbol::Stop) {
            // Keep the primary action column stable regardless of telemetry or bitrate.
            width = std::max(
                {width, fm.horizontalAdvance(translated("dock.start")), fm.horizontalAdvance(translated("dock.stop"))});
        }
        return {width + icon_size() + (symbol == Symbol::Settings ? 22 : 28), std::max(36, fm.height() + 14)};
    }
    QSize minimumSizeHint() const override { return symbol == Symbol::Emergency ? QSize(0, 32) : sizeHint(); }
    int heightForWidth(int width) const override
    {
        if (symbol != Symbol::Emergency || width >= sizeHint().width())
            return sizeHint().height();
        const QRect bounds(0, 0, std::max(1, width - icon_size() - 28), QWIDGETSIZE_MAX);
        return std::max(36, fontMetrics().boundingRect(bounds, Qt::TextWordWrap, text()).height() + 14);
    }

    bool event(QEvent *event) override
    {
        // Suppress physical repeats without a delay that could discard an urgent cancel.
        if (event->type() == QEvent::MouseButtonDblClick ||
            ((event->type() == QEvent::KeyPress || event->type() == QEvent::KeyRelease) &&
             static_cast<QKeyEvent *>(event)->isAutoRepeat()))
            return true;
        if (event->type() == QEvent::FocusIn)
            keyboard_focus = static_cast<QFocusEvent *>(event)->reason() != Qt::MouseFocusReason;
        if (event->type() == QEvent::HoverEnter || event->type() == QEvent::HoverLeave)
            update();
        return QPushButton::event(event);
    }

    void focusInEvent(QFocusEvent *event) override
    {
        QPushButton::focusInEvent(event);
        if (event->reason() != Qt::TabFocusReason && event->reason() != Qt::BacktabFocusReason)
            return;
        // The emergency footer is fixed. A focused output must be visible above it.
        for (auto *parent = parentWidget(); parent; parent = parent->parentWidget()) {
            if (auto *area = qobject_cast<QScrollArea *>(parent)) {
                area->ensureWidgetVisible(this, 0, 8);
                break;
            }
        }
    }

    void paintEvent(QPaintEvent *) override
    {
        const QPalette colors = parentWidget() ? parentWidget()->palette() : palette();
        const QColor surface = colors.window().color();
        const QColor foreground = tone(colors, Tone::Text);
        const bool high = high_contrast(colors);
        const bool primary = symbol == Symbol::Start || symbol == Symbol::Check;
        const bool danger = symbol == Symbol::Emergency || symbol == Symbol::Forget;
        const bool enabled = isEnabled(), hover = enabled && underMouse();
        QColor fill = high ? surface : mix(surface, colors.button().color(), .5);
        QColor ink = danger ? tone(colors, Tone::Danger) : foreground;
        if (!enabled) {
            ink = tone(colors, Tone::Secondary);
        } else if (primary) {
            fill = readable(colors.highlight().color(), surface, 3.15);
            ink = colors.highlightedText().color();
        } else if (danger && !high) {
            fill = mix(surface, ink, .055);
        }
        if (enabled && !high && (hover || isDown()))
            fill = mix(fill, ink, isDown() ? .14 : .075);
        if (primary && enabled)
            fill = readable(fill, surface, 3.15);
        ink = readable(ink, fill);
        QColor edge = primary && enabled ? fill : readable(mix(surface, ink, .28), fill, 3.1);
        if (high || danger || hover)
            edge = ink;
        edge = readable(edge, surface, 3.1);

        QPainter painter(this);
        painter.setRenderHint(QPainter::Antialiasing);
        const bool focus = hasFocus() && keyboard_focus;
        const qreal inset = focus ? 3.5 : 2.5;
        const QRectF box = QRectF(rect()).adjusted(inset, inset, -inset, -inset);
#ifdef Q_OS_MACOS
        constexpr qreal radius = 8;
#else
        constexpr qreal radius = 5;
#endif
        painter.setBrush(fill);
        painter.setPen(QPen(edge, 1));
        painter.drawRoundedRect(box, radius, radius);
        if (focus) {
            painter.setBrush(Qt::NoBrush);
            painter.setPen(QPen(tone(colors, primary ? Tone::Text : Tone::Accent), 2));
            painter.drawRoundedRect(QRectF(rect()).adjusted(1, 1, -1, -1), radius + 1, radius + 1);
        }
        painter.setPen(ink);
        const int extent = icon_size();
        const int left = std::max(8, (width() - extent - 6 - fontMetrics().horizontalAdvance(text())) / 2);
        icon().paint(&painter, QRect(left, (height() - extent) / 2, extent, extent));
        const bool wrap = symbol == Symbol::Emergency && width() < sizeHint().width();
        const int flags = wrap ? Qt::TextWordWrap : Qt::TextSingleLine;
        painter.drawText(rect().adjusted(left + extent + 6, 0, -left, 0), Qt::AlignCenter | flags, text());
    }
};

DockButton *button(QWidget *owner, const QString &id, const QString &text, Symbol symbol)
{
    return new DockButton(owner, id, text, symbol);
}

enum class Kind { Body, Title, Caption, State, Summary, Notice };

// QLabel keeps its full plain text for accessibility. Word-boundary wrapping also handles
// long unbroken destination names and URLs without squeezing the adjacent button.
class Readout final : public QLabel
{
    Kind kind;
    Tone tint;
    Symbol badge = Symbol::Routes;

    int layout_text(QPainter *painter, int available) const
    {
        const auto colors = palette();
        const QColor ink = painter ? tone(colors, tint) : QColor();
        const bool summary = kind == Kind::Summary;
        const int inset = summary ? 42 : kind == Kind::State ? 14 : kind == Kind::Notice ? 24 : 0;
        const int column = std::max(1, available - inset);
        auto draw = [&](const QString &value, bool secondary, int top) {
            if (value.isEmpty())
                return 0;
            auto face = font();
            const double factor = secondary || kind == Kind::Caption || kind == Kind::State ? .92 : summary ? 1.12 : 1.;
            if (face.pixelSize() > 0)
                face.setPixelSize(qRound(face.pixelSize() * factor));
            else if (face.pointSizeF() > 0.)
                face.setPointSizeF(face.pointSizeF() * factor);
            if (secondary)
                face.setWeight(QFont::Normal);
            QTextLayout paragraphs(value, face);
            QTextOption option;
            option.setWrapMode(QTextOption::WrapAtWordBoundaryOrAnywhere);
            paragraphs.setTextOption(option);
            paragraphs.beginLayout();
            int height = 0;
            while (true) {
                auto line = paragraphs.createLine();
                if (!line.isValid())
                    break;
                line.setLineWidth(column);
                line.setPosition({0, qreal(height)});
                height += qCeil(line.height());
            }
            paragraphs.endLayout();
            if (painter) {
                painter->setPen(secondary ? tone(colors, Tone::Secondary) : ink);
                if (summary && !text().contains('\n'))
                    top += std::max(0, (36 - height) / 2);
                paragraphs.draw(painter, QPointF(inset, top));
            }
            return height;
        };
        const auto value = text();
        const auto split = summary ? value.indexOf('\n') : -1;
        const int first = draw(split >= 0 ? value.left(split) : value, false, 0);
        const int second = split >= 0 ? draw(value.mid(split + 1), true, first) : 0;
        const int height = std::max(fontMetrics().height(), summary ? std::max(36, first + second) : first);
        if (!painter)
            return height;
        painter->setRenderHint(QPainter::Antialiasing);
        painter->setPen(Qt::NoPen);
        if (summary) {
            auto accent = tone(colors, tint == Tone::Text ? Tone::Accent : tint);
            const QRectF area(0, (height - 36) / 2., 36, 36);
            if (high_contrast(colors)) {
                painter->setBrush(colors.window());
            } else if (badge == Symbol::Routes) {
                // A small accent mark is the only gradient in the dock. The rest stays opaque.
                QLinearGradient gradient(area.topLeft(), area.bottomRight());
                const auto base = colors.highlight().color();
                gradient.setColorAt(0, readable(mix(base, Qt::white, .18), Qt::white, 3.1));
                gradient.setColorAt(1, readable(base.darker(115), Qt::white, 3.1));
                painter->setBrush(gradient);
                accent = Qt::white;
            } else {
                painter->setBrush(mix(colors.window().color(), accent, .12));
            }
            painter->drawRoundedRect(area, 10, 10);
            draw_symbol(*painter, badge, area.adjusted(6, 6, -6, -6), accent);
        } else if (kind == Kind::State) {
            painter->setBrush(ink);
            painter->drawEllipse(QPointF(5, std::min(first, fontMetrics().height()) / 2.), 3.5, 3.5);
        } else if (kind == Kind::Notice) {
            draw_symbol(*painter, badge, QRectF(0, 0, 18, 18), ink);
        }
        return height;
    }

  public:
    Readout(QWidget *owner, Kind style, const QString &value = {})
        : QLabel(owner), kind(style), tint(style == Kind::Caption ? Tone::Secondary : Tone::Text)
    {
        setTextFormat(Qt::PlainText);
        setWordWrap(true);
        QSizePolicy policy(QSizePolicy::Ignored, QSizePolicy::Preferred);
        policy.setHeightForWidth(true);
        setSizePolicy(policy);
        if (kind == Kind::Title || kind == Kind::Summary || kind == Kind::State) {
            QFont emphasis;
            emphasis.setWeight(QFont::DemiBold);
            setFont(emphasis);
        }
        setText(value);
    }

    void set_tone(Tone next, Symbol mark = Symbol::Routes)
    {
        if (tint != next || badge != mark) {
            tint = next;
            badge = mark;
            update();
        }
    }

    QSize minimumSizeHint() const override { return {0, fontMetrics().height()}; }
    QSize sizeHint() const override { return {180, heightForWidth(180)}; }
    int heightForWidth(int width) const override { return layout_text(nullptr, width); }

    void paintEvent(QPaintEvent *) override
    {
        QPainter painter(this);
        layout_text(&painter, width());
    }
};

Readout *label(QWidget *owner, const QString &text = {}, Kind kind = Kind::Body)
{
    return new Readout(owner, kind, text);
}

// Let large rows consume vertical scroll space instead of compressing labels and controls.
class DestinationList final : public QWidget
{
    bool event(QEvent *event) override
    {
        const bool handled = QWidget::event(event);
        if (layout() && (event->type() == QEvent::LayoutRequest || event->type() == QEvent::Resize)) {
            const int needed = layout()->heightForWidth(width());
            if (needed >= 0 && minimumHeight() != needed)
                setMinimumHeight(needed);
        }
        return handled;
    }
};

class Divider final : public QWidget
{
  public:
    explicit Divider(QWidget *owner) : QWidget(owner) { setFixedHeight(1); }
    void paintEvent(QPaintEvent *) override
    {
        const auto colors = palette();
        QPainter(this).fillRect(
            rect(), mix(colors.window().color(), tone(colors, Tone::Text), high_contrast(colors) ? .7 : .15));
    }
};

// Large accessibility fonts get a second line for the control, never a clipped label.
class ActionLine final : public QWidget
{
    QBoxLayout *body;
    DockButton *control;

    void reflow()
    {
        int required = control->sizeHint().width() + std::max(120, fontMetrics().height() * 6);
        // Avoid oscillating when wrapping makes the vertical scrollbar appear and disappear.
        if (control->objectName().startsWith("oms-output-") && body->direction() == QBoxLayout::TopToBottom)
            required += style()->pixelMetric(QStyle::PM_ScrollBarExtent);
        body->setDirection(width() < required ? QBoxLayout::TopToBottom : QBoxLayout::LeftToRight);
    }

  public:
    ActionLine(QWidget *parent, QVBoxLayout *column, DockButton *action)
        : QWidget(parent), body(new QBoxLayout(QBoxLayout::LeftToRight, this)), control(action)
    {
        body->setContentsMargins(0, 0, 0, 0);
        body->setSpacing(8);
        body->addLayout(column, 1);
        body->addWidget(action);
        reflow();
    }
    void resizeEvent(QResizeEvent *event) override
    {
        QWidget::resizeEvent(event);
        reflow();
    }
    void changeEvent(QEvent *event) override
    {
        QWidget::changeEvent(event);
        if (event->type() == QEvent::FontChange || event->type() == QEvent::StyleChange)
            reflow();
    }
};

struct Ticket {
    uint64_t epoch, serial, revision;
    bool start;
    bool operator==(const Ticket &) const = default;
};

struct Row {
    QWidget *container;
    Readout *title;
    Readout *status;
    Readout *metadata;
    Readout *detail;
    DockButton *action;
    Divider *separator;
    Ticket ticket{};
};

QHash<QString, Row> controls;

Row &ensure_row(const QString &id)
{
    if (auto it = controls.find(id); it != controls.end())
        return *it;
    auto *container = new QWidget(rows->parentWidget());
    auto *layout = new QVBoxLayout(container);
    layout->setContentsMargins(0, 8, 0, 0);
    layout->setSpacing(1);
    auto *column = new QVBoxLayout;
    column->setSpacing(1);
    auto *action = button(container, "oms-output-" + id, {}, Symbol::Start);
    Row row{container,
            label(container, {}, Kind::Title),
            label(container, {}, Kind::State),
            label(container, {}, Kind::Caption),
            label(container, {}, Kind::Caption),
            action,
            new Divider(container)};
    row.title->setObjectName("oms-title-" + id);
    row.status->setObjectName("oms-state-" + id);
    row.metadata->setObjectName("oms-meta-" + id);
    row.detail->setObjectName("oms-detail-" + id);
    column->addWidget(row.title);
    column->addWidget(row.status);
    layout->addWidget(new ActionLine(container, column, action));
    layout->addWidget(row.metadata);
    layout->addWidget(row.detail);
    layout->addSpacing(4);
    layout->addWidget(row.separator);
    // The ticket belongs to the clicked snapshot even if a new snapshot arrives before dispatch.
    QObject::connect(action, &QPushButton::clicked, action, [id]() {
        auto it = controls.constFind(id);
        if (!timer || it == controls.cend())
            return;
        QTimer::singleShot(0, timer, [id, ticket = it->ticket, at = generation] {
            const auto current = controls.constFind(id);
            if (at == generation && current != controls.cend() && current->ticket == ticket &&
                current->action->isEnabled())
                oms_action(id.toUtf8().constData(), ticket.start, ticket.epoch, ticket.serial, ticket.revision);
        });
    });
    return *controls.insert(id, row);
}

void update_display(const char *json)
{
    if (!json || !dock || !timer)
        return;
    const auto root = QJsonDocument::fromJson(QByteArray(json)).object();
    if (!root.value("items").isArray())
        return;
    bool epoch_ok, serial_ok, revision_ok;
    const auto epoch = root.value("epoch").toString().toULongLong(&epoch_ok);
    const auto serial = root.value("serial").toString().toULongLong(&serial_ok);
    const auto revision = root.value("revision").toString().toULongLong(&revision_ok);
    if (!epoch_ok || !serial_ok || !revision_ok)
        return;

    notice->setText(root.value("notice").toString());
    notice->setVisible(!notice->text().isEmpty());
    QSet<QString> seen;
    int position = 0, live_count = 0;
    double kbps = 0;
    bool busy = false, measured = true, reordered = false;
    const auto items = root.value("items").toArray();
    for (const auto &value : items) {
        const auto item = value.toObject();
        const auto data = item.value("row").toObject();
        const QString id = data.value("id").toString();
        if (id.isEmpty() || id.contains(QChar::Null) || seen.contains(id))
            continue;
        seen.insert(id);
        Row &row = ensure_row(id);
        // Updating in place preserves keyboard focus while telemetry changes.
        if (rows->indexOf(row.container) != position) {
            rows->insertWidget(position, row.container);
            reordered = true;
        }
        ++position;
        row.separator->setVisible(position < items.size());

        const auto name = item.value("name").toString();
        const auto protocol = item.value("protocol").toString();
        const auto state = data.value("state").toString();
        const bool start = state == "idle" || state == "failed";
        const bool cancel = state == "starting" || state == "retry";
        const bool live = state == "live";
        busy |= !start;
        if (live) {
            ++live_count;
            measured &= data.value("kbps").isDouble();
            kbps += data.value("kbps").toDouble();
        }
        const auto action = start    ? translated("dock.start")
                            : cancel ? translated("dock.cancel")
                                     : translated("dock.stop");
        row.ticket = {epoch, serial, revision, start};
        row.action->set_symbol(start ? Symbol::Start : cancel ? Symbol::Cancel : Symbol::Stop);
        row.action->setText(action);
        const auto accessible = translated("dock.accessible_action").arg(name, action);
        if (row.action->accessibleName() != accessible)
            row.action->setAccessibleName(accessible);
        row.action->setEnabled(start || cancel || live);
        row.title->setText(name);
        const auto mode = item.value("linked").toBool() ? translated("dock.linked") : translated("dock.independent");
        const bool plaintext = protocol.compare("RTMP", Qt::CaseInsensitive) == 0;
        QString metadata = translated("dock.row_title").arg(protocol, mode);
        if (plaintext)
            metadata += " · " + translated("dock.unencrypted");
        row.metadata->setText(metadata);
        row.metadata->set_tone(plaintext ? Tone::Waiting : Tone::Secondary);
        auto status = live                  ? translated("dock.live")
                      : state == "starting" ? translated("dock.connecting")
                      : state == "retry"    ? translated("dock.retry")
                      : state == "stopping" ? translated("dock.stopping")
                      : state == "failed"   ? translated("dock.failed")
                      : state == "idle"     ? translated("dock.idle")
                                            : translated("dock.unknown");
        if (live && data.value("kbps").isDouble())
            status = translated("dock.rate").arg(status).arg(data.value("kbps").toDouble() / 1000., 0, 'f', 2);
        row.status->setText(status);
        row.status->set_tone(live                ? Tone::Live
                             : state == "failed" ? Tone::Danger
                             : state == "idle"   ? Tone::Secondary
                                                 : Tone::Waiting);
        QStringList details;
        if (data.value("pending").toBool())
            details << translated("dock.pending");
        if (start && protocol != "SRT" && !data.value("has_key").toBool())
            details << translated("dock.no_key");
        const auto detail = data.value("detail").toString();
        if (!detail.isEmpty())
            details << detail;
        row.detail->setText(details.join(" · "));
        row.detail->setVisible(!details.isEmpty());
        const auto description =
            status + " · " + metadata + (details.isEmpty() ? QString{} : " · " + row.detail->text());
        if (row.action->accessibleDescription() != description)
            row.action->setAccessibleDescription(description);
    }
    for (auto it = controls.begin(); it != controls.end();) {
        if (seen.contains(it.key())) {
            ++it;
            continue;
        }
        reordered = true;
        delete it->container;
        it = controls.erase(it);
    }
    if (reordered) {
        QWidget *previous = settings_control;
        for (int i = 0; i < rows->count(); ++i) {
            auto *next = rows->itemAt(i)->widget()->findChild<QPushButton *>();
            QWidget::setTabOrder(previous, next);
            previous = next;
        }
        QWidget::setTabOrder(previous, stop_control);
    }
    empty->setVisible(position == 0);
    totals->set_tone(live_count ? Tone::Live : Tone::Text);
    const auto summary = live_count && measured
                             ? translated("dock.estimate").arg(live_count).arg(position).arg(kbps / 1000.0, 0, 'f', 2)
                             : translated("dock.count").arg(live_count).arg(position);
    totals->setText(summary);
    const int interval = busy ? 100 : 200;
    if (timer->interval() != interval)
        timer->setInterval(interval);
}

QPointer<QDialog> current_prompt;

// The line editor stays in password mode, including while the operator holds Reveal.
// Draw the visible value only into this field and never place it in another widget or property.
class SecretEdit final : public QLineEdit
{
    Q_OBJECT
    bool revealing = false;

    static bool private_query(Qt::InputMethodQuery query)
    {
        return query == Qt::ImSurroundingText || query == Qt::ImCurrentSelection || query == Qt::ImTextBeforeCursor ||
               query == Qt::ImTextAfterCursor;
    }

    static bool ends_reveal(QEvent *event)
    {
        switch (event->type()) {
        case QEvent::FocusOut:
        case QEvent::Hide:
        case QEvent::WindowDeactivate:
        case QEvent::UngrabMouse:
        case QEvent::EnabledChange:
            return true;
        case QEvent::KeyPress: {
            const auto key = static_cast<QKeyEvent *>(event)->key();
            return key == Qt::Key_Tab || key == Qt::Key_Backtab || key == Qt::Key_Escape;
        }
        default:
            return false;
        }
    }

  public:
    using QLineEdit::QLineEdit;
    void reveal(bool active)
    {
        if (active == revealing)
            return;
        revealing = active;
        deselect();
        setAttribute(Qt::WA_TransparentForMouseEvents, active);
        update();
    }

    bool eventFilter(QObject *owner, QEvent *event) override
    {
        if (revealing && ends_reveal(event))
            reveal(false);
        return QLineEdit::eventFilter(owner, event);
    }

    QVariant inputMethodQuery(Qt::InputMethodQuery query) const override
    {
        return private_query(query) ? QVariant{} : QLineEdit::inputMethodQuery(query);
    }

    // Qt's platform input context can invoke this nonvirtual overload through the meta-object
    // instead of sending a QInputMethodQueryEvent to the editor.
    Q_INVOKABLE QVariant inputMethodQuery(Qt::InputMethodQuery query, QVariant argument) const
    {
        return private_query(query) ? QVariant{} : QLineEdit::inputMethodQuery(query, argument);
    }

    bool event(QEvent *event) override
    {
        if (revealing && ends_reveal(event))
            reveal(false);
        if (event->type() == QEvent::InputMethodQuery) {
            auto *queries = static_cast<QInputMethodQueryEvent *>(event);
            // Some platform backends use the argument-taking overload of inputMethodQuery.
            const bool handled = QLineEdit::event(event);
            for (auto key :
                 {Qt::ImSurroundingText, Qt::ImCurrentSelection, Qt::ImTextBeforeCursor, Qt::ImTextAfterCursor}) {
                if (queries->queries().testFlag(key))
                    queries->setValue(key, {});
            }
            return handled;
        }
        return QLineEdit::event(event);
    }

    void paintEvent(QPaintEvent *event) override
    {
        if (!revealing)
            QLineEdit::paintEvent(event);
        QPainter painter(this);
        if (revealing) {
            QStyleOptionFrame frame;
            initStyleOption(&frame);
            style()->drawPrimitive(QStyle::PE_PanelLineEdit, &frame, &painter, this);
            const auto bounds =
                style()->subElementRect(QStyle::SE_LineEditContents, &frame, this).marginsRemoved(textMargins());
            painter.save();
            painter.setClipRect(bounds);
            painter.setPen(readable(palette().text().color(), palette().base().color()));
            painter.drawText(bounds, Qt::AlignVCenter | Qt::AlignLeft | Qt::TextSingleLine, text());
            painter.restore();
        }
        const auto colors = palette();
        const auto boundary =
            readable(mix(colors.base().color(), colors.text().color(), .25), colors.base().color(), 3.1);
        const qreal inset = hasFocus() ? 1. : .5;
        painter.setRenderHint(QPainter::Antialiasing);
        painter.setPen(QPen(hasFocus() ? tone(colors, Tone::Accent) : boundary, 2 * inset));
        painter.setBrush(Qt::NoBrush);
        painter.drawRoundedRect(QRectF(rect()).adjusted(inset, inset, -inset, -inset), 4, 4);
    }
};

SecretEdit *secret_row(QDialog *dialog, QVBoxLayout *layout, const QString &title, const char *id)
{
    auto *field = new SecretEdit(dialog);
    field->setObjectName(id);
    field->setMinimumHeight(36);
    field->setTextMargins(8, 0, 8, 0);
    field->setAccessibleName(title);
    field->setEchoMode(QLineEdit::Password);
    field->setContextMenuPolicy(Qt::NoContextMenu);
    field->setInputMethodHints(Qt::ImhSensitiveData | Qt::ImhNoPredictiveText | Qt::ImhNoAutoUppercase |
                               Qt::ImhHiddenText);
    auto *reveal = button(dialog, QString("oms-reveal-") + id, translated("dock.reveal"), Symbol::Reveal);
    reveal->setAccessibleName(translated("dock.reveal_label").arg(title, reveal->text()));
    reveal->installEventFilter(field);
    QObject::connect(reveal, &QPushButton::pressed, field, [field] { field->reveal(true); });
    QObject::connect(reveal, &QPushButton::released, field, [field] { field->reveal(false); });
    auto *row = new QHBoxLayout;
    row->setSpacing(8);
    row->addWidget(field, 1);
    row->addWidget(reveal);
    auto *group = new QVBoxLayout;
    group->setSpacing(4);
    auto *caption = label(dialog, title, Kind::Title);
    caption->setBuddy(field);
    group->addWidget(caption);
    group->addLayout(row);
    layout->addLayout(group);
    return field;
}

void clear_prompt()
{
    if (!current_prompt)
        return;
    for (auto *field : current_prompt->findChildren<QLineEdit *>()) {
        field->setEchoMode(QLineEdit::Password);
        // Reset the editor and its undo history before overwriting our remaining copy.
        auto value = field->text();
        field->setText({});
        volatile unsigned char *data = reinterpret_cast<volatile unsigned char *>(value.data());
        for (qsizetype i = 0; i < value.size() * qsizetype(sizeof(QChar)); ++i)
            data[i] = 0;
    }
    delete current_prompt.data();
}

// Only wipe buffers we own. Qt and the receiving service may hold separate copies.
void wipe(QByteArray &bytes)
{
    volatile char *data = bytes.data();
    for (qsizetype i = 0; i < bytes.size(); ++i)
        data[i] = 0;
}

void prompt(uint64_t token, const char *title, const char *server, bool srt, bool encrypted, bool forget,
            bool has_saved_key)
{
    clear_prompt();
    if (!timer || !main_window || !title || !server)
        return;
    auto *dialog = new QDialog(main_window);
    current_prompt = dialog;
    dialog->setObjectName("oms-credentials");
    dialog->setWindowTitle(forget ? translated("dock.forget_title") : translated("dock.credentials_title"));
    dialog->setMinimumWidth(396);
    auto *layout = new QVBoxLayout(dialog);
    layout->setContentsMargins(20, 20, 20, 16);
    layout->setSpacing(12);
    auto *destination = label(dialog, QString::fromUtf8(title) + "\n" + QString::fromUtf8(server), Kind::Summary);
    destination->setObjectName("oms-destination");
    destination->set_tone(forget ? Tone::Danger : Tone::Text, forget ? Symbol::Forget : Symbol::Lock);
    // A valid public application path may approach a kilobyte. Keep it fully inspectable
    // without pushing the input or the cancellation action beyond the available display.
    if (destination->heightForWidth(dialog->minimumWidth() - 40) > 128) {
        auto *address = new QScrollArea(dialog);
        address->setAccessibleName(translated("dock.server"));
        address->setWidgetResizable(true);
        address->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
        address->setFrameShape(QFrame::NoFrame);
        address->setFixedHeight(128);
        auto *content = new DestinationList;
        auto *column = new QVBoxLayout(content);
        column->setContentsMargins(0, 0, 0, 0);
        column->addWidget(destination);
        address->setWidget(content);
        content->setAutoFillBackground(false);
        address->viewport()->setAutoFillBackground(false);
        layout->addWidget(address);
    } else {
        layout->addWidget(destination);
    }
    layout->addWidget(new Divider(dialog));
    SecretEdit *key = nullptr, *password = nullptr;
    QCheckBox *store = nullptr;
    if (forget) {
        layout->addWidget(label(dialog, translated("dock.forget_question"), Kind::Title));
    } else {
        key = secret_row(dialog, layout, srt ? translated("dock.stream_id") : translated("dock.stream_key"), "oms-key");
        if (srt && encrypted)
            password = secret_row(dialog, layout, translated("dock.passphrase"), "oms-password");
        store = new QCheckBox(translated("dock.save_keychain"), dialog);
        store->setObjectName("oms-save");
        store->setMinimumHeight(32);
        store->setChecked(true);
        layout->addWidget(store);
        if (has_saved_key) {
            store->setEnabled(false);
            layout->addWidget(label(dialog, translated("dock.forget_before_session"), Kind::Caption));
        }
    }
    auto *error = label(dialog, {}, Kind::Notice);
    error->setObjectName("oms-error");
    error->set_tone(Tone::Danger, Symbol::Info);
    error->hide();
    layout->addWidget(error);
    auto *buttons = new QDialogButtonBox(dialog);
    auto *accept = button(dialog, "oms-accept", forget ? translated("dock.forget") : translated("dock.confirm"),
                          forget ? Symbol::Forget : Symbol::Check);
    auto *cancel = button(dialog, "oms-cancel", translated("dock.cancel"), Symbol::Cancel);
    buttons->addButton(accept, QDialogButtonBox::ActionRole);
    buttons->addButton(cancel, QDialogButtonBox::RejectRole);
    layout->addWidget(new Divider(dialog));
    layout->addWidget(buttons);

    // Returning through the timer avoids calling Rust from an active Rust-to-Qt call.
    // A cancelled or replaced dialog expires before any queued handlers can read its fields.
    QPointer<QDialog> owner = dialog;
    QObject::connect(cancel, &QPushButton::clicked, dialog, &QDialog::reject);
    QObject::connect(
        dialog, &QDialog::rejected, timer,
        [token, owner] {
            if (!owner)
                return;
            clear_prompt();
            oms_key_reply(token, 0, nullptr, nullptr);
        },
        Qt::QueuedConnection);
    QObject::connect(
        accept, &QPushButton::clicked, timer,
        [=] {
            if (!owner || !owner->isVisible())
                return;
            if (forget) {
                clear_prompt();
                oms_key_reply(token, 3, nullptr, nullptr);
                return;
            }
            const auto valid_key = [srt](const QString &value) {
                return (srt || !value.isEmpty()) && value.isValidUtf16() &&
                       std::none_of(value.cbegin(), value.cend(),
                                    [](QChar c) { return c.category() == QChar::Other_Control; });
            };
            const auto valid_pass = [](const QString &value) {
                return value.size() >= 10 && value.size() <= 79 &&
                       std::all_of(value.cbegin(), value.cend(),
                                   [](QChar c) { return c.unicode() >= 32 && c.unicode() <= 126; });
            };
            if (!valid_key(key->text()) || (password && !valid_pass(password->text()))) {
                error->setText(password ? translated("dock.invalid_srt") : translated("dock.invalid_key"));
                error->show();
                owner->adjustSize();
                return;
            }
            auto key_bytes = key->text().toUtf8();
            auto pass_bytes = password ? password->text().toUtf8() : QByteArray{};
            const int mode = store->isChecked() ? 1 : 2;
            clear_prompt();
            oms_key_reply(token, mode, key_bytes.constData(), pass_bytes.constData());
            wipe(key_bytes);
            wipe(pass_bytes);
        },
        Qt::QueuedConnection);
    if (forget)
        cancel->setFocus(Qt::OtherFocusReason);
    else
        key->setFocus(Qt::OtherFocusReason);
    dialog->adjustSize();
    if (layout->hasHeightForWidth())
        dialog->resize(dialog->width(), layout->heightForWidth(dialog->width()));
    dialog->show();
}

void schedule(int action)
{
    if (!timer)
        return;
    if (action == 9) {
        ++generation;
        clear_prompt();
    }
    QTimer::singleShot(0, timer, [action] {
        if (attached)
            oms_event(action);
    });
}

void frontend_event(enum obs_frontend_event event, void *) noexcept
{
    if (!attached)
        return;
    switch (event) {
    case OBS_FRONTEND_EVENT_FINISHED_LOADING:
        blog(LOG_INFO, "[obs-multistream] ready");
        oms_event(1);
        break;
    case OBS_FRONTEND_EVENT_STREAMING_STARTED:
        oms_event(2);
        break;
    case OBS_FRONTEND_EVENT_STREAMING_STOPPING:
        oms_event(3);
        break;
    case OBS_FRONTEND_EVENT_STREAMING_STOPPED:
        oms_event(4);
        break;
    case OBS_FRONTEND_EVENT_PROFILE_CHANGING:
    case OBS_FRONTEND_EVENT_SCENE_COLLECTION_CHANGING:
        ++generation;
        clear_prompt();
        oms_event(5);
        break;
    case OBS_FRONTEND_EVENT_PROFILE_CHANGED:
    case OBS_FRONTEND_EVENT_PROFILE_RENAMED:
    case OBS_FRONTEND_EVENT_SCENE_COLLECTION_CHANGED:
        ++generation;
        clear_prompt();
        oms_event(6);
        break;
    case OBS_FRONTEND_EVENT_SCRIPTING_SHUTDOWN:
    case OBS_FRONTEND_EVENT_EXIT:
        oms_detach();
        oms_event(7);
        break;
    default:
        break;
    }
}
} // namespace

extern "C" uint32_t oms_api_version() noexcept
{
    return LIBOBS_API_VER;
}
extern "C" bool oms_init() noexcept
{
    if (attached || dock)
        return false;
    main_window = static_cast<QWidget *>(obs_frontend_get_main_window());
    if (!main_window)
        return false;
    auto widget = std::make_unique<QWidget>();
    auto *layout = new QVBoxLayout(widget.get());
    layout->setContentsMargins(12, 12, 12, 12);
    layout->setSpacing(8);
    widget->setAutoFillBackground(true);
    auto *settings = button(widget.get(), "oms-settings", translated("dock.settings"), Symbol::Settings);
    auto *stop = button(widget.get(), "oms-stop", translated("dock.stop_all"), Symbol::Emergency);
    settings_control = settings;
    stop_control = stop;
    stop->setProperty("class", "text-danger");
    stop->setAccessibleDescription(translated("dock.stop_hint"));
    stop->setToolTip(stop->accessibleDescription());
    totals = label(widget.get(), {}, Kind::Summary);
    totals->setObjectName("oms-summary");
    auto *summary = new QVBoxLayout;
    summary->addWidget(totals);
    layout->addWidget(new ActionLine(widget.get(), summary, settings));
    layout->addWidget(new Divider(widget.get()));
    auto *scroll = new QScrollArea(widget.get());
    scroll->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    scroll->setWidgetResizable(true);
    scroll->setFrameShape(QFrame::NoFrame);
    scroll->setFocusPolicy(Qt::NoFocus);
    auto *list = new DestinationList;
    auto *content = new QVBoxLayout(list);
    content->setContentsMargins(0, 0, 0, 0);
    content->setSpacing(0);
    notice = label(list, {}, Kind::Notice);
    notice->setObjectName("oms-notice");
    notice->set_tone(Tone::Accent, Symbol::Info);
    notice->hide();
    content->addWidget(notice);
    empty = label(list, translated("dock.empty"), Kind::Notice);
    empty->set_tone(Tone::Secondary, Symbol::Broadcast);
    content->addWidget(empty);
    rows = new QVBoxLayout;
    rows->setSpacing(0);
    content->addLayout(rows);
    content->addStretch(1);
    scroll->setWidget(list);
    scroll->viewport()->setAutoFillBackground(false);
    list->setAutoFillBackground(false);
    layout->addWidget(scroll, 1);
    layout->addWidget(new Divider(widget.get()));
    layout->addWidget(stop);

    if (!obs_frontend_add_dock_by_id(dock_id, oms_tr("dock.title"), widget.get()))
        return false;
    dock = widget.release();
    timer = new QTimer(dock);
    QObject::connect(timer, &QTimer::timeout, timer, [] {
        if (attached)
            oms_tick();
    });
    QObject::connect(settings, &QPushButton::clicked, timer, [] { schedule(8); });
    QObject::connect(stop, &QPushButton::clicked, timer, [] { schedule(9); });
    settings_menu = static_cast<QAction *>(obs_frontend_add_tools_menu_qaction(oms_tr("dock.open_menu")));
    stop_menu = static_cast<QAction *>(obs_frontend_add_tools_menu_qaction(oms_tr("dock.stop_menu")));
    if (settings_menu)
        QObject::connect(settings_menu, &QAction::triggered, timer, [] { schedule(8); });
    if (stop_menu)
        QObject::connect(stop_menu, &QAction::triggered, timer, [] { schedule(9); });
    attached = true;
    obs_frontend_add_event_callback(frontend_event, nullptr);
    timer->start(200);
    return true;
}

extern "C" void oms_display(const char *json) noexcept
{
    update_display(json);
}
extern "C" void oms_prompt(uint64_t token, const char *title, const char *server, bool srt, bool encrypted,
                           bool has_saved_key) noexcept
{
    prompt(token, title, server, srt, encrypted, false, has_saved_key);
}
extern "C" void oms_confirm_forget(uint64_t token, const char *title, const char *server) noexcept
{
    prompt(token, title, server, false, false, true, false);
}
extern "C" void oms_cancel_prompt() noexcept
{
    clear_prompt();
}
extern "C" void oms_detach() noexcept
{
    if (!attached)
        return;
    attached = false;
    ++generation;
    obs_frontend_remove_event_callback(frontend_event, nullptr);
    clear_prompt();
    // Destroy the queued-call context before the host releases dock widgets and unloads us.
    delete timer.data();
    delete settings_menu.data();
    delete stop_menu.data();
    controls.clear();
    rows = nullptr;
    notice = nullptr;
    totals = nullptr;
    empty = nullptr;
    settings_control.clear();
    stop_control.clear();
    if (dock)
        obs_frontend_remove_dock(dock_id);
    dock.clear();
    main_window.clear();
    blog(LOG_INFO, "[obs-multistream] stopped");
}

#include "dock.moc"
