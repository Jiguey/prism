#pragma once
#include "settings.h"
#include <KDecoration3/DecoratedWindow>
#include <KDecoration3/Decoration>
#include <KDecoration3/DecorationSettings>
#include <memory>

namespace KDecoration3
{
class DecorationButtonGroup;
class DecorationShadow;
}

namespace PrismDeco
{
class Decoration : public KDecoration3::Decoration
{
    Q_OBJECT
public:
    explicit Decoration(QObject *parent = nullptr, const QVariantList &args = QVariantList());
    ~Decoration() override;

    void paint(QPainter *painter, const QRectF &repaintRegion) override;
    const Settings &prism() const { return m_s; }
    QColor titleBarColor() const;
    QColor fontColor() const;
    int buttonBox() const { return m_s.buttonSize + 8; }
    bool isTiled() const;
    bool titleBarHidden() const;
    bool isMaximizedAny() const { return window()->isMaximized(); }

public Q_SLOTS:
    bool init() override;

private Q_SLOTS:
    void reconfigure();
    void recalculateBorders();
    void updateButtonsGeometry();
    void updateTitleBar();

private:
    qreal borderSize(bool bottom) const;
    bool hasNoBorders() const;
    void createButtons();
    void updateShadow();
    std::shared_ptr<KDecoration3::DecorationShadow> createShadow(qreal strengthScale) const;
    QPair<QRectF, Qt::Alignment> captionRect() const;
    QPainterPath titleBarPath(const QRectF &r) const;

    Settings m_s;
    KDecoration3::DecorationButtonGroup *m_left = nullptr;
    KDecoration3::DecorationButtonGroup *m_right = nullptr;
};
}
