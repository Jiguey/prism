cmake_minimum_required(VERSION 3.16)
project(prismdecoration VERSION 0.1.0)

set(QT_DEFAULT_MAJOR_VERSION 6)
find_package(ECM REQUIRED NO_MODULE)
set(CMAKE_MODULE_PATH ${ECM_MODULE_PATH})
include(KDEInstallDirs)
include(KDECMakeSettings)
include(KDECompilerSettings NO_POLICY_SCOPE)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_AUTOMOC ON)

find_package(Qt6 REQUIRED COMPONENTS Core Gui Svg Qml)
find_package(KF6 REQUIRED COMPONENTS CoreAddons Config GuiAddons)
find_package(KDecoration3 REQUIRED)

add_library(prismdecoration MODULE
    src/decoration.cpp
    src/button.cpp
    src/boxshadowrenderer.cpp
)
set_target_properties(prismdecoration PROPERTIES OUTPUT_NAME org.kde.prismdecoration)
target_link_libraries(prismdecoration PRIVATE
    Qt6::Core Qt6::Gui Qt6::Svg
    KF6::CoreAddons KF6::ConfigCore KF6::GuiAddons
    KDecoration3::KDecoration
)
install(TARGETS prismdecoration DESTINATION lib/qt6/plugins/org.kde.kdecoration3)
