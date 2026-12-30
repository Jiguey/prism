#include "decoration.h"
#include "boxshadowrenderer.h"
#include "button.h"

#include <KDecoration3/DecorationButtonGroup>
#include <KDecoration3/DecorationShadow>
#include <KDecoration3/ScaleHelpers>
#include <KPluginFactory>

#include <QFileSystemWatcher>
#include <QPainter>
#include <QStandardPaths>
#include <QPainterPath>
#include <QTimer>

K_PLUGIN_FACTORY_WITH_JSON(PrismDecoFactory, "prismdecoration.json", registerPlugin<PrismDeco::Decoration>();)

namespace
{
struct ShadowParams {
    QPoint offset;
    int radius;
    qreal opacity;
};
struct Composite {
    QPoint offset;
    ShadowParams a;
    ShadowParams b;
};
// Same five sizes as Breeze, so "Large" looks familiar.
const Composite kShadows[] = {
    {{0, 0}, {{0, 0}, 0, 0}, {{0, 0}, 0, 0}},
    {{0, 4}, {{0, 0}, 16, 1}, {{0, -2}, 8, 0.4}},
    {{0, 8}, {{0, 0}, 32, 0.9}, {{0, -4}, 16, 0.3}},
    {{0, 12}, {{0, 0}, 48, 0.8}, {{0, -6}, 24, 0.2}},
    {{0, 16}, {{0, 0}, 64, 0.7}, {{0, -8}, 32, 0.1}},
};
constexpr int kShadowOverlap = 3;
}

namespace
{
/// One watcher for every window. KWin doesn't tell a decoration when its own
/// settings file changes, so the files are watched directly: Prism's, and
/// kwinrc (for "follow Window corners"). Editors and kwriteconfig replace the
/// file, which drops the watch, so each event re-adds the path.
QFileSystemWatcher *configWatcher()
{
    static QFileSystemWatcher *w = [] {
        auto *watcher = new QFileSystemWatcher;
        const QString dir = QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation);
        watcher->addPath(dir + QStringLiteral("/prismdecorationrc"));
        watcher->addPath(dir + QStringLiteral("/kwinrc"));
        return watcher;
    }();
    return w;
}
}

namespace PrismDeco
{
using KDecoration3::ColorGroup;
using KDecoration3::ColorRole;

Decoration::Decoration(QObject *parent, const QVariantList &args)
    : KDecoration3::Decoration(parent, args)
{
}

Decoration::~Decoration() = default;

bool Decoration::init()
{
    reconfigure();
    connect(configWatcher(), &QFileSystemWatcher::fileChanged, this, [this](const QString &path) {
        if (!configWatcher()->files().contains(path)) {
            configWatcher()->addPath(path);
        }
        // Several writes arrive together; read once, after they settle.
        QTimer::singleShot(80, this, &Decoration::reconfigure);
    });
    auto s = settings();
    connect(s.get(), &KDecoration3::DecorationSettings::borderSizeChanged, this, &Decoration::recalculateBorders);
    connect(s.get(), &KDecoration3::DecorationSettings::fontChanged, this, [this] { update(); });
    connect(s.get(), &KDecoration3::DecorationSettings::reconfigured, this, &Decoration::reconfigure);
    connect(s.get(), &KDecoration3::DecorationSettings::decorationButtonsLeftChanged, this, [this] {
        QTimer::singleShot(0, this, &Decoration::updateButtonsGeometry);
    });
    connect(s.get(), &KDecoration3::DecorationSettings::decorationButtonsRightChanged, this, [this] {
        QTimer::singleShot(0, this, &Decoration::updateButtonsGeometry);
    });

    auto w = window();
    connect(w, &KDecoration3::DecoratedWindow::activeChanged, this, [this] {
        updateShadow();
        update();
    });
    connect(w, &KDecoration3::DecoratedWindow::captionChanged, this, [this] { update(titleBar()); });
    connect(w, &KDecoration3::DecoratedWindow::adjacentScreenEdgesChanged, this, &Decoration::recalculateBorders);
    connect(w, &KDecoration3::DecoratedWindow::maximizedHorizontallyChanged, this, &Decoration::recalculateBorders);
    connect(w, &KDecoration3::DecoratedWindow::maximizedVerticallyChanged, this, &Decoration::recalculateBorders);
    connect(w, &KDecoration3::DecoratedWindow::shadedChanged, this, &Decoration::recalculateBorders);
    connect(w, &KDecoration3::DecoratedWindow::widthChanged, this, &Decoration::updateTitleBar);
    connect(w, &KDecoration3::DecoratedWindow::widthChanged, this, &Decoration::updateButtonsGeometry);
    connect(w, &KDecoration3::DecoratedWindow::maximizedChanged, this, &Decoration::recalculateBorders);
    connect(w, &KDecoration3::DecoratedWindow::maximizedChanged, this, &Decoration::updateTitleBar);
    connect(w, &KDecoration3::DecoratedWindow::maximizedChanged, this, &Decoration::updateButtonsGeometry);
    connect(w, &KDecoration3::DecoratedWindow::nextScaleChanged, this, &Decoration::recalculateBorders);
    connect(this, &KDecoration3::Decoration::bordersChanged, this, &Decoration::updateTitleBar);
    connect(this, &KDecoration3::Decoration::bordersChanged, this, &Decoration::updateButtonsGeometry);

    createButtons();
    updateShadow();
    return true;
}

void Decoration::reconfigure()
{
    m_s = Settings::load();
    recalculateBorders();
    updateShadow();
    QTimer::singleShot(0, this, &Decoration::updateButtonsGeometry);
    update();
}

bool Decoration::isTiled() const
{
    const auto e = window()->adjacentScreenEdges();
    return window()->isMaximized() || e.testFlag(Qt::LeftEdge) || e.testFlag(Qt::RightEdge) || e.testFlag(Qt::TopEdge) || e.testFlag(Qt::BottomEdge);
}

bool Decoration::titleBarHidden() const
{
    return m_s.hideTitleBar == 2 || (m_s.hideTitleBar == 1 && window()->isMaximized());
}

/// The border size in use: this decoration's own choice, or KWin's.
static KDecoration3::BorderSize effectiveBorder(int own, KDecoration3::BorderSize kwin)
{
    static const KDecoration3::BorderSize map[] = {KDecoration3::BorderSize::None,
                                                   KDecoration3::BorderSize::NoSides,
                                                   KDecoration3::BorderSize::Tiny,
                                                   KDecoration3::BorderSize::Normal,
                                                   KDecoration3::BorderSize::Large,
                                                   KDecoration3::BorderSize::VeryLarge,
                                                   KDecoration3::BorderSize::Huge};
    return own >= 0 && own <= 6 ? map[own] : kwin;
}

bool Decoration::hasNoBorders() const
{
    return effectiveBorder(m_s.borderSize, settings()->borderSize()) == KDecoration3::BorderSize::None;
}

QColor Decoration::titleBarColor() const
{
    const bool active = window()->isActive();
    QColor c = active ? m_s.activeColor : m_s.inactiveColor;
    if (!c.isValid() && m_s.matchWindowColor) {
        c = window()->palette().window().color();
    }
    if (!c.isValid()) {
        c = window()->color(active ? ColorGroup::Active : ColorGroup::Inactive, ColorRole::TitleBar);
    }
    c.setAlphaF(c.alphaF() * m_s.titleBarOpacity / 100.0);
    return c;
}

QColor Decoration::fontColor() const
{
    const bool active = window()->isActive();
    const QColor c = active ? m_s.activeText : m_s.inactiveText;
    return c.isValid() ? c : window()->color(active ? ColorGroup::Active : ColorGroup::Inactive, ColorRole::Foreground);
}

qreal Decoration::borderSize(bool bottom) const
{
    const qreal scale = window()->nextScale();
    const qreal base = std::max<qreal>(KDecoration3::pixelSize(scale), KDecoration3::snapToPixelGrid(settings()->smallSpacing(), scale));
    switch (effectiveBorder(m_s.borderSize, settings()->borderSize())) {
    case KDecoration3::BorderSize::None:
        return 0;
    case KDecoration3::BorderSize::NoSides:
        return bottom ? KDecoration3::snapToPixelGrid(std::max(4.0, base), scale) : 0;
    case KDecoration3::BorderSize::Normal:
        return base * 2;
    case KDecoration3::BorderSize::Large:
        return base * 3;
    case KDecoration3::BorderSize::VeryLarge:
        return base * 4;
    case KDecoration3::BorderSize::Huge:
        return base * 5;
    case KDecoration3::BorderSize::VeryHuge:
        return base * 6;
    case KDecoration3::BorderSize::Oversized:
        return base * 10;
    default: // Tiny
        return bottom ? KDecoration3::snapToPixelGrid(std::max(4.0, base), scale) : base;
    }
}

void Decoration::recalculateBorders()
{
    const auto edges = window()->adjacentScreenEdges();
    const bool maxH = window()->isMaximizedHorizontally();
    const bool maxV = window()->isMaximizedVertically();
    const bool left = maxH || edges.testFlag(Qt::LeftEdge);
    const bool right = maxH || edges.testFlag(Qt::RightEdge);
    const bool bottomEdge = maxV || edges.testFlag(Qt::BottomEdge);
    const qreal scale = window()->nextScale();

    const qreal top = titleBarHidden() ? (window()->isMaximized() ? 0 : borderSize(true)) : KDecoration3::snapToPixelGrid(m_s.titleBarHeight, scale);
    setBorders(QMarginsF(left ? 0 : borderSize(false),
                         top,
                         right ? 0 : borderSize(false),
                         (window()->isShaded() || bottomEdge) ? 0 : borderSize(true)));

    // A strip outside the frame that still grabs the mouse for resizing.
    const qreal ext = KDecoration3::snapToPixelGrid(settings()->largeSpacing(), scale);
    setResizeOnlyBorders(QMarginsF(hasNoBorders() && !maxH ? ext : 0, maxV ? 0 : ext, hasNoBorders() && !maxH ? ext : 0, hasNoBorders() && !maxV ? ext : 0));

    // KWin clips the whole window to this, so the client's own corners round too.
    const qreal r = isTiled() ? 0 : m_s.cornerRadius;
    setBorderRadius(KDecoration3::BorderRadius(r, r, r, r));
}

void Decoration::updateTitleBar()
{
    setTitleBar(QRectF(0, 0, size().width(), borderTop()));
}

void Decoration::createButtons()
{
    m_left = new KDecoration3::DecorationButtonGroup(KDecoration3::DecorationButtonGroup::Position::Left, this, &Button::create);
    m_right = new KDecoration3::DecorationButtonGroup(KDecoration3::DecorationButtonGroup::Position::Right, this, &Button::create);
    updateButtonsGeometry();
}

void Decoration::updateButtonsGeometry()
{
    if (!m_left || !m_right) {
        return;
    }
    const qreal box = buttonBox();
    const auto all = m_left->buttons() + m_right->buttons();
    for (auto *b : all) {
        b->setGeometry(QRectF(0, 0, box, box));
    }
    const qreal y = std::max<qreal>(0, (borderTop() - box) / 2.0);
    const qreal side = m_s.sideMargin;
    m_left->setSpacing(m_s.buttonSpacing);
    m_right->setSpacing(m_s.buttonSpacing);
    m_left->setPos(QPointF(side + borderLeft(), y));
    m_right->setPos(QPointF(size().width() - m_right->geometry().width() - side - borderRight(), y));
    update();
}

QPainterPath Decoration::titleBarPath(const QRectF &r) const
{
    QPainterPath p;
    const qreal rad = isTiled() ? 0 : std::min<qreal>(m_s.cornerRadius, std::min(r.width(), r.height()) / 2);
    if (rad <= 0) {
        p.addRect(r);
        return p;
    }
    p.moveTo(r.left(), r.bottom());
    p.lineTo(r.left(), r.top() + rad);
    p.arcTo(QRectF(r.left(), r.top(), 2 * rad, 2 * rad), 180, -90);
    p.lineTo(r.right() - rad, r.top());
    p.arcTo(QRectF(r.right() - 2 * rad, r.top(), 2 * rad, 2 * rad), 90, -90);
    p.lineTo(r.right(), r.bottom());
    p.closeSubpath();
    return p;
}

void Decoration::paint(QPainter *painter, const QRectF &repaintRegion)
{
    painter->setRenderHint(QPainter::Antialiasing);
    painter->setPen(Qt::NoPen);

    if (!window()->isShaded()) {
        // The frame: only the border strips below the title bar show (the client covers the rest).
        painter->save();
        painter->setClipRect(QRectF(0, borderTop(), size().width(), size().height() - borderTop()));
        QColor frame = window()->color(window()->isActive() ? ColorGroup::Active : ColorGroup::Inactive, ColorRole::Frame);
        painter->setBrush(frame);
        painter->drawRect(rect());
        painter->restore();
    }

    const QRectF bar(0, 0, size().width(), borderTop());
    if (titleBarHidden()) {
        return;
    }
    if (bar.intersects(repaintRegion)) {
        painter->save();
        painter->setCompositionMode(QPainter::CompositionMode_Source);
        QColor base = titleBarColor();
        if (m_s.gradient && window()->isActive()) {
            QLinearGradient g(0, 0, 0, bar.height());
            g.setColorAt(0.0, base.lighter(100 + m_s.gradientIntensity));
            g.setColorAt(0.8, base);
            painter->setBrush(g);
        } else {
            painter->setBrush(base);
        }
        painter->drawPath(titleBarPath(bar));
        painter->restore();

        if (m_s.separator) {
            QColor line = fontColor();
            line.setAlpha(45);
            painter->setPen(QPen(line, 1));
            painter->drawLine(QPointF(0, bar.bottom() - 0.5), QPointF(bar.right(), bar.bottom() - 0.5));
        }
        painter->setPen(Qt::NoPen);

        QFont f = settings()->font();
        if (!m_s.titleFont.isEmpty()) {
            f.fromString(m_s.titleFont);
        }
        painter->setFont(f);
        painter->setPen(fontColor());
        const auto [cap, align] = captionRect();
        const QString text = painter->fontMetrics().elidedText(window()->caption(), Qt::ElideMiddle, int(cap.width()));
        painter->drawText(cap, align | Qt::TextSingleLine, text);

        m_left->paint(painter, repaintRegion);
        m_right->paint(painter, repaintRegion);
    }
}

QPair<QRectF, Qt::Alignment> Decoration::captionRect() const
{
    const qreal leftEdge = m_left->buttons().isEmpty() ? m_s.sideMargin : m_left->geometry().right() + m_s.sideMargin;
    const qreal rightEdge = m_right->buttons().isEmpty() ? m_s.sideMargin : size().width() - m_right->geometry().left() + m_s.sideMargin;
    const QRectF maxRect(leftEdge, 0, size().width() - leftEdge - rightEdge, borderTop());
    switch (m_s.alignment) {
    case 0:
        return {maxRect, Qt::AlignVCenter | Qt::AlignLeft};
    case 2:
        return {maxRect, Qt::AlignVCenter | Qt::AlignRight};
    default: {
        // Centred on the whole window when it fits, else squeezed between the buttons.
        QFont f = settings()->font();
        if (!m_s.titleFont.isEmpty()) {
            f.fromString(m_s.titleFont);
        }
        const qreal w = QFontMetrics(f).boundingRect(window()->caption()).width();
        const qreal x = (size().width() - w) / 2;
        if (x < leftEdge || x + w > size().width() - rightEdge) {
            return {maxRect, Qt::AlignVCenter | Qt::AlignHCenter};
        }
        return {QRectF(0, 0, size().width(), borderTop()), Qt::AlignCenter};
    }
    }
}

void Decoration::updateShadow()
{
    setShadow(createShadow(window()->isActive() ? 1.0 : 0.5));
}

std::shared_ptr<KDecoration3::DecorationShadow> Decoration::createShadow(qreal strengthScale) const
{
    const bool inactive = !window()->isActive() && m_s.separateInactiveShadow;
    const auto &p = kShadows[std::clamp(inactive ? m_s.inactiveShadowSize : m_s.shadowSize, 0, 4)];
    const QColor shadowColor = inactive ? m_s.inactiveShadowColor : m_s.shadowColor;
    const int shadowStrength = inactive ? m_s.inactiveShadowStrength : m_s.shadowStrength;
    if (std::max(p.a.radius, p.b.radius) == 0) {
        return nullptr;
    }
    auto withAlpha = [](QColor c, qreal a) {
        c.setAlphaF(std::clamp(a, 0.0, 1.0));
        return c;
    };
    const QSize box = BoxShadowRenderer::calculateMinimumBoxSize(p.a.radius).expandedTo(BoxShadowRenderer::calculateMinimumBoxSize(p.b.radius));
    BoxShadowRenderer renderer;
    renderer.setBorderRadius(m_s.cornerRadius + 0.5);
    renderer.setBoxSize(box);
    // A separate inactive shadow sets its own strength, so no extra dimming on top.
    const qreal strength = shadowStrength / 100.0 * (inactive ? 1.0 : strengthScale);
    renderer.addShadow(p.a.offset, p.a.radius, withAlpha(shadowColor, p.a.opacity * strength));
    renderer.addShadow(p.b.offset, p.b.radius, withAlpha(shadowColor, p.b.opacity * strength));
    QImage texture = renderer.render();

    QPainter painter(&texture);
    painter.setRenderHint(QPainter::Antialiasing);
    const QRectF outer = texture.rect();
    QRectF boxRect(QPoint(0, 0), box);
    boxRect.moveCenter(outer.center());
    const QMarginsF padding(boxRect.left() - outer.left() - kShadowOverlap - p.offset.x(),
                            boxRect.top() - outer.top() - kShadowOverlap - p.offset.y(),
                            outer.right() - boxRect.right() - kShadowOverlap + p.offset.x(),
                            outer.bottom() - boxRect.bottom() - kShadowOverlap + p.offset.y());
    QRectF inner = outer - padding;
    inner.adjust(2, 2, -2, -2);
    painter.setPen(Qt::NoPen);
    painter.setBrush(Qt::black);
    painter.setCompositionMode(QPainter::CompositionMode_DestinationOut);
    painter.drawRoundedRect(inner, m_s.cornerRadius + 0.5, m_s.cornerRadius + 0.5);
    painter.end();

    auto shadow = std::make_shared<KDecoration3::DecorationShadow>();
    shadow->setPadding(padding);
    shadow->setInnerShadowRect(QRectF(outer.center(), QSizeF(1, 1)));
    shadow->setShadow(texture);
    return shadow;
}
}

#include "decoration.moc"
