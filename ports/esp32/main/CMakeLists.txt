if(FERRITE_QEMU)
    set(COMPONENTS_DIR "${CMAKE_CURRENT_LIST_DIR}/../../../../components")
    idf_component_register(SRCS "main.c" "qemu_stubs.c"
                           INCLUDE_DIRS "." "${COMPONENTS_DIR}/amoled/include" "${COMPONENTS_DIR}/hostlink/include"
                           REQUIRES appswitch esp_driver_gpio esp_timer pthread heap
                           EMBED_FILES "../../../../spectrum/examples/hello.tap"
                                       "../../../../spectrum/games/horace-goes-to-the-tower/horace.tzx"
                                       "../qemu/test128.z80"
                           LDFRAGMENTS "ferrite.lf")
    target_compile_definitions(${COMPONENT_LIB} PRIVATE FERRITE_QEMU=1)
    if(FERRITE_QEMU_PROFILE)
        target_compile_definitions(${COMPONENT_LIB} PRIVATE QEMU_PROFILE=1)
    endif()
    set(HW_LIBS)
else()
    idf_component_register(SRCS "main.c"
                           INCLUDE_DIRS "."
                           REQUIRES amoled hostlink appswitch esp_driver_gpio esp_timer pthread heap
                           LDFRAGMENTS "ferrite.lf")
    set(HW_LIBS idf::amoled idf::hostlink)
endif()

# ---- the Rust part (rust/): a staticlib for xtensa-esp32s3-espidf, std, built with cargo +esp
set(RUST_DIR "${CMAKE_CURRENT_LIST_DIR}/../rust")
set(RUST_TARGET_DIR "${CMAKE_BINARY_DIR}/rust-target")
set(RUST_LIB_RAW "${RUST_TARGET_DIR}/xtensa-esp32s3-espidf/release/libferrite_esp32.a")
# libzz_*: sorts after libxtensa.a in the generated linker script (see rust/place_hot.py).
set(RUST_LIB "${CMAKE_BINARY_DIR}/libzz_ferrite_rust.a")
# rust/place_hot.py copies the library to RUST_LIB and renames the hottest functions'
# sections to .ferrite_hot, which ferrite.lf places in IRAM.
add_custom_target(ferrite_rust ALL
    COMMAND ${CMAKE_COMMAND} -E env CARGO_TARGET_DIR=${RUST_TARGET_DIR}
            cargo +esp build --release
    COMMAND python3 ${RUST_DIR}/place_hot.py ${RUST_LIB_RAW} ${RUST_LIB} ${CMAKE_OBJCOPY}
    WORKING_DIRECTORY ${RUST_DIR}
    BYPRODUCTS ${RUST_LIB}
    USES_TERMINAL)
add_library(ferrite_rust_lib STATIC IMPORTED GLOBAL)
set_target_properties(ferrite_rust_lib PROPERTIES IMPORTED_LOCATION ${RUST_LIB})
add_dependencies(ferrite_rust_lib ferrite_rust)
add_dependencies(${COMPONENT_LIB} ferrite_rust)
# The Rust code calls into these (and into newlib / pthread, linked anyway).
target_link_libraries(${COMPONENT_LIB} PRIVATE ferrite_rust_lib
    ${HW_LIBS} idf::appswitch idf::pthread idf::esp_timer idf::heap idf::esp_driver_gpio)
