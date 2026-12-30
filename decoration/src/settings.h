// Settings for the Prism window decoration, read from ~/.config/prismdecorationrc
// ([Windeco] group). Prism's Appearance → Decorations page writes this file.
#pragma once
#include <KConfigGroup>
#include <KSharedConfig>
#include <QColor>
#include <QDir>
#include <QStandardPaths>
#include <QString>

namespace PrismDeco
{
struct Settings {
    int titleBarHeight = 30; // exact px, the whole title bar
    int buttonSize = 18; // px, the icon drawn inside each button
    int buttonSpacing = 6;
    int sideMargin = 8;
    int cornerRadius = 10;
    bool followWindowRadius = false; // use the Rounded Corners effect's radius instead
    int alignment = 1; // 0 left, 1 centre, 2 right
    int titleBarOpacity = 100; // %
    QColor activeColor; // invalid = the colour scheme's
    QColor inactiveColor;
    QColor activeText;
    QColor inactiveText;
    QString iconSet; // folder under ~/.local/share/prism/decoration-icons; empty = built-in symbols
    bool hoverBackground = true;
    int hideTitleBar = 0; // 0 never, 1 when maximised, 2 always
    int borderSize = -1; // -1 follow KWin; else 0 none, 1 no sides, 2 tiny, 3 normal, 4 large, 5 very large, 6 huge
    bool separator = false; // a line under the title bar
    bool matchWindowColor = false; // title bar takes the window's own colour
    QString titleFont; // empty = the system title bar font
    bool gradient = false;
    int gradientIntensity = 20; // %
    bool animations = true; // button hover fade
    bool separateInactiveShadow = false;
    int inactiveShadowSize = 3;
    int inactiveShadowStrength = 50;
    QColor inactiveShadowColor = Qt::black;
    int shadowSize = 3; // 0 none … 4 very large
    int shadowStrength = 100; // %
    QColor shadowColor = Qt::black;

    static QColor color(const KConfigGroup &g, const char *key)
    {
        const QString v = g.readEntry(key, QString());
        QColor c(v);
        return c.isValid() ? c : QColor();
    }

    static Settings load()
    {
        auto cfg = KSharedConfig::openConfig(QStringLiteral("prismdecorationrc"), KConfig::SimpleConfig);
        cfg->reparseConfiguration();
        const KConfigGroup g(cfg, QStringLiteral("Windeco"));
        Settings s;
        s.titleBarHeight = qBound(16, g.readEntry("TitleBarHeight", s.titleBarHeight), 96);
        s.buttonSize = qBound(8, g.readEntry("ButtonSize", s.buttonSize), 64);
        s.buttonSpacing = qBound(0, g.readEntry("ButtonSpacing", s.buttonSpacing), 40);
        s.sideMargin = qBound(0, g.readEntry("SideMargin", s.sideMargin), 60);
        s.cornerRadius = qBound(0, g.readEntry("CornerRadius", s.cornerRadius), 40);
        s.followWindowRadius = g.readEntry("FollowWindowRadius", s.followWindowRadius);
        if (s.followWindowRadius) {
            // Defer to the Window corners setting while that effect is on.
            auto kw = KSharedConfig::openConfig(QStringLiteral("kwinrc"), KConfig::SimpleConfig);
            kw->reparseConfiguration();
            if (KConfigGroup(kw, QStringLiteral("Plugins")).readEntry("kwin4_effect_shapecornersEnabled", false)) {
                s.cornerRadius = qBound(0, KConfigGroup(kw, QStringLiteral("Round-Corners")).readEntry("Size", 20), 40);
            }
        }
        s.alignment = qBound(0, g.readEntry("TitleAlignment", s.alignment), 2);
        s.titleBarOpacity = qBound(0, g.readEntry("TitleBarOpacity", s.titleBarOpacity), 100);
        s.activeColor = color(g, "ActiveColor");
        s.inactiveColor = color(g, "InactiveColor");
        s.activeText = color(g, "ActiveTextColor");
        s.inactiveText = color(g, "InactiveTextColor");
        s.iconSet = g.readEntry("IconSet", QString());
        s.hoverBackground = g.readEntry("HoverBackground", s.hoverBackground);
        s.hideTitleBar = qBound(0, g.readEntry("HideTitleBar", s.hideTitleBar), 2);
        s.borderSize = qBound(-1, g.readEntry("BorderSize", s.borderSize), 6);
        s.separator = g.readEntry("Separator", s.separator);
        s.matchWindowColor = g.readEntry("MatchWindowColor", s.matchWindowColor);
        s.titleFont = g.readEntry("TitleFont", QString());
        s.gradient = g.readEntry("Gradient", s.gradient);
        s.gradientIntensity = qBound(0, g.readEntry("GradientIntensity", s.gradientIntensity), 100);
        s.animations = g.readEntry("Animations", s.animations);
        s.separateInactiveShadow = g.readEntry("SeparateInactiveShadow", s.separateInactiveShadow);
        s.inactiveShadowSize = qBound(0, g.readEntry("InactiveShadowSize", s.inactiveShadowSize), 4);
        s.inactiveShadowStrength = qBound(10, g.readEntry("InactiveShadowStrength", s.inactiveShadowStrength), 100);
        const QColor isc(g.readEntry("InactiveShadowColor", QString()));
        if (isc.isValid()) {
            s.inactiveShadowColor = isc;
        }
        s.shadowSize = qBound(0, g.readEntry("ShadowSize", s.shadowSize), 4);
        s.shadowStrength = qBound(10, g.readEntry("ShadowStrength", s.shadowStrength), 100);
        const QColor sc(g.readEntry("ShadowColor", QString()));
        if (sc.isValid()) {
            s.shadowColor = sc;
        }
        return s;
    }

    static QString iconRoot()
    {
        return QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + QStringLiteral("/prism/decoration-icons");
    }
};
}
