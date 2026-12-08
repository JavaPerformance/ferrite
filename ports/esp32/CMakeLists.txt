# Ferrite (Rust ZX Spectrum core) for the LilyGO T-Display-S3 AMOLED.
# The app logic is a Rust staticlib (rust/), built by main/CMakeLists.txt with the
# Xtensa Rust toolchain (espup) and linked into this ESP-IDF project. The display,
# USB host link and app switch are the shared C components of /root/thingy/components.
cmake_minimum_required(VERSION 3.16)
set(EXTRA_COMPONENT_DIRS "${CMAKE_CURRENT_LIST_DIR}/../../../components")
# QEMU test build (qemu/run.sh): stubs replace the display and the USB host link.
if(FERRITE_QEMU)
    set(EXCLUDE_COMPONENTS amoled hostlink)
endif()
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(ferrite)
