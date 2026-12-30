#include "button.h"
#include "decoration.h"

#include <KDecoration3/DecoratedWindow>
#include <QFile>
#include <QPainter>
#include <QPainterPath>

namespace PrismDeco
{
using KDecoration3::DecorationButtonType;

Button::Button(DecorationButtonType type, Decoration *decoration, QObject *parent)
    : DecorationButton(type, decoration, parent)
{
    connect(decoration->window(), &KDecoration3::DecoratedWindow::iconChanged, this, [this] { update(); });
    m_fade = new QVariantAnimation(this);
    m_fade->setDuration(120);
    m_fade->setEasingCurve(QEasingCurve::InOutQuad);
    connect(m_fade, &QVariantAnimation::valueChanged, this, [this](const QVariant &v) {
        m_hover = v.toReal();
        update();
    });
    connect(this, &KDecoration3::DecorationButton::hoveredChanged, this, [this](bool hovered) {
        auto *d = deco();
        if (!d || !d->prism().animations) {
            m_hover = hovered ? 1 : 0;
            update();
            return;
        }
        m_fade->stop();
        m_fade->setStartValue(m_hover);
        m_fade->setEndValue(hovered ? 1.0 : 0.0);
        m_fade->start();
    });
}

Button *Button::create(DecorationButtonType type, KDecoration3::Decoration *decoration, QObject *parent)
{
    auto *d = qobject_cast<Decoration *>(decoration);
    if (!d) {
        return nullptr;
    }
    auto *b = new Button(type, d, parent);
    auto *w = d->window();
    switch (type) {
    case DecorationButtonType::Close:
        b->setVisible(w->isCloseable());
        connect(w, &KDecoration3::DecoratedWindow::closeableChanged, b, &Button::setVisible);
        break;
    case DecorationButtonType::Maximize:
        b->setVisible(w->isMaximizeable());
        connect(w, &KDecoration3::DecoratedWindow::maximizeableChanged, b, &Button::setVisible);
        break;
    case DecorationButtonType::Minimize:
        b->setVisible(w->isMinimizeable());
        connect(w, &KDecoration3::DecoratedWindow::minimizeableChanged, b, &Button::setVisible);
        break;
    case DecorationButtonType::ContextHelp:
        b->setVisible(w->providesContextHelp());
        connect(w, &KDecoration3::DecoratedWindow::providesContextHelpChanged, b, &Button::setVisible);
        break;
    case DecorationButtonType::Shade:
        b->setVisible(w->isShadeable());
        connect(w, &KDecoration3::DecoratedWindow::shadeableChanged, b, &Button::setVisible);
        break;
    default:
        break;
    }
    return b;
}

Decoration *Button::deco() const
{
    return qobject_cast<Decoration *>(decoration());
}

/// The SVG file name (no extension) this button looks up in the icon set.
QString Button::iconName() const
{
    switch (type()) {
    case DecorationButtonType::Close:
        return QStringLiteral("close");
    case DecorationButtonType::Maximize:
        return isChecked() ? QStringLiteral("restore") : QStringLiteral("maximize");
    case DecorationButtonType::Minimize:
        return QStringLiteral("minimize");
    case DecorationButtonType::OnAllDesktops:
        return isChecked() ? QStringLiteral("pinned") : QStringLiteral("pin");
    case DecorationButtonType::KeepAbove:
        return QStringLiteral("keep-above");
    case DecorationButtonType::KeepBelow:
        return QStringLiteral("keep-below");
    case DecorationButtonType::Shade:
        return isChecked() ? QStringLiteral("unshade") : QStringLiteral("shade");
    case DecorationButtonType::ContextHelp:
        return QStringLiteral("help");
    default:
        return {};
    }
}

/// Draws `<set>/<name>[-hover|-inactive].svg`, with `currentColor` replaced by `fg`.
bool Button::paintSvg(QPainter *painter, const QRectF &box, const QColor &fg) const
{
    auto *d = deco();
    if (d->prism().iconSet.isEmpty()) {
        return false;
    }
    const QString dir = Settings::iconRoot() + QLatin1Char('/') + d->prism().iconSet + QLatin1Char('/');
    const QString name = iconName();
    if (name.isEmpty()) {
        return false;
    }
    QStringList candidates;
    if (!d->window()->isActive()) {
        candidates << name + QStringLiteral("-inactive");
    }
    if (isHovered() || isPressed()) {
        candidates << name + QStringLiteral("-hover");
    }
    candidates << name;
    for (const QString &c : candidates) {
        QFile f(dir + c + QStringLiteral(".svg"));
        if (!f.open(QIODevice::ReadOnly)) {
            continue;
        }
        QByteArray data = f.readAll();
        data.replace("currentColor", fg.name(QColor::HexRgb).toUtf8());
        QSvgRenderer renderer(data);
        if (!renderer.isValid()) {
            continue;
        }
        renderer.render(painter, box);
        return true;
    }
    return false;
}

/// Plain strokes for when no icon set is chosen or a file is missing.
void Button::paintBuiltIn(QPainter *painter, const QRectF &box, const QColor &fg) const
{
    painter->save();
    painter->translate(box.topLeft());
    painter->scale(box.width() / 18.0, box.height() / 18.0);
    QPen pen(fg);
    pen.setWidthF(1.4);
    pen.setCapStyle(Qt::RoundCap);
    pen.setJoinStyle(Qt::RoundJoin);
    painter->setPen(pen);
    painter->setBrush(Qt::NoBrush);
    switch (type()) {
    case DecorationButtonType::Close:
        painter->drawLine(QPointF(5, 5), QPointF(13, 13));
        painter->drawLine(QPointF(13, 5), QPointF(5, 13));
        break;
    case DecorationButtonType::Maximize:
        if (isChecked()) {
            painter->drawRect(QRectF(5.5, 7.5, 7, 6));
            painter->drawPolyline(QPolygonF{QPointF(7.5, 7.5), QPointF(7.5, 5), QPointF(14, 5), QPointF(14, 11.5), QPointF(12.5, 11.5)});
        } else {
            painter->drawRect(QRectF(5, 5, 8, 8));
        }
        break;
    case DecorationButtonType::Minimize:
        painter->drawLine(QPointF(5, 12), QPointF(13, 12));
        break;
    case DecorationButtonType::OnAllDesktops:
        painter->setBrush(isChecked() ? QBrush(fg) : QBrush(Qt::NoBrush));
        painter->drawEllipse(QRectF(5, 5, 8, 8));
        break;
    case DecorationButtonType::KeepAbove:
        painter->drawPolyline(QPolygonF{QPointF(5, 11), QPointF(9, 7), QPointF(13, 11)});
        break;
    case DecorationButtonType::KeepBelow:
        painter->drawPolyline(QPolygonF{QPointF(5, 7), QPointF(9, 11), QPointF(13, 7)});
        break;
    case DecorationButtonType::Shade:
        painter->drawLine(QPointF(5, 6), QPointF(13, 6));
        painter->drawPolyline(QPolygonF{QPointF(5, 10), QPointF(9, 14), QPointF(13, 10)});
        break;
    case DecorationButtonType::ContextHelp:
        painter->drawText(QRectF(0, 0, 18, 18), Qt::AlignCenter, QStringLiteral("?"));
        break;
    default:
        break;
    }
    painter->restore();
}

void Button::paint(QPainter *painter, const QRectF &)
{
    auto *d = deco();
    if (!d) {
        return;
    }
    const QRectF geo = geometry();
    const QColor fg = d->fontColor();

    if (type() == DecorationButtonType::Menu) {
        d->window()->icon().paint(painter, QRectF(geo.center() - QPointF(d->prism().buttonSize / 2.0, d->prism().buttonSize / 2.0),
                                                  QSizeF(d->prism().buttonSize, d->prism().buttonSize)).toRect());
        return;
    }
    if (type() == DecorationButtonType::Spacer) {
        return;
    }

    painter->save();
    painter->setRenderHint(QPainter::Antialiasing);
    const qreal hover = isPressed() ? 1.0 : m_hover;
    if (d->prism().hoverBackground && hover > 0.01) {
        QColor bg = type() == DecorationButtonType::Close ? QColor(229, 72, 77) : fg;
        bg.setAlphaF((type() == DecorationButtonType::Close ? (isPressed() ? 0.8 : 1.0) : (isPressed() ? 0.28 : 0.16)) * hover);
        painter->setPen(Qt::NoPen);
        painter->setBrush(bg);
        painter->drawEllipse(geo);
    }
    const qreal s = d->prism().buttonSize;
    const QRectF iconBox(geo.center() - QPointF(s / 2, s / 2), QSizeF(s, s));
    QColor drawFg = fg;
    if (type() == DecorationButtonType::Close && d->prism().hoverBackground && hover > 0.5) {
        drawFg = Qt::white;
    }
    if (!paintSvg(painter, iconBox, drawFg)) {
        paintBuiltIn(painter, iconBox, drawFg);
    }
    painter->restore();
}
}
