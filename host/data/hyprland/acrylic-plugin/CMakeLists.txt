cmake_minimum_required(VERSION 3.20)
project(winpoint_acrylic LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 23)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(PkgConfig REQUIRED)
pkg_check_modules(HYPRLAND REQUIRED hyprland)
pkg_check_modules(PANGOCAIRO REQUIRED pangocairo)
pkg_check_modules(EIS REQUIRED libeis-1.0)

add_library(winpoint-acrylic SHARED main.cpp)
set_target_properties(winpoint-acrylic PROPERTIES PREFIX "" OUTPUT_NAME "winpoint-acrylic")

target_include_directories(winpoint-acrylic PRIVATE ${HYPRLAND_INCLUDE_DIRS} ${PANGOCAIRO_INCLUDE_DIRS} ${EIS_INCLUDE_DIRS})
target_compile_options(winpoint-acrylic PRIVATE
    -O2 -Wall -Wextra -Wno-unused-parameter -fPIC
    ${HYPRLAND_CFLAGS_OTHER} ${PANGOCAIRO_CFLAGS_OTHER} ${EIS_CFLAGS_OTHER}
)
target_link_libraries(winpoint-acrylic PRIVATE GLESv2 wayland-server xcb ${PANGOCAIRO_LIBRARIES})

