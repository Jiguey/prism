#pragma once
#include <KDecoration3/DecorationButton>
#include <QHash>
#include <QSvgRenderer>
#include <QVariantAnimation>
#include <memory>

namespace PrismDeco
{
class Decoration;

class Button : public KDecoration3::DecorationButton
{
    Q_OBJECT
public:
    Button(KDecoration3::DecorationButtonType type, Decoration *decoration, QObject *parent);
    static Button *create(KDecoration3::DecorationButtonType type, KDecoration3::Decoration *decoration, QObject *parent);
    void paint(QPainter *painter, const QRectF &repaintRegion) override;

private:
    QString iconName() const;
    bool paintSvg(QPainter *painter, const QRectF &box, const QColor &fg) const;
    void paintBuiltIn(QPainter *painter, const QRectF &box, const QColor &fg) const;
    Decoration *deco() const;
    QVariantAnimation *m_fade = nullptr;
    qreal m_hover = 0;
};
}
