cmake_minimum_required(VERSION 3.16)
project(stream_asr_native LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
set(CMAKE_POLICY_VERSION_MINIMUM 3.5 CACHE STRING "" FORCE)

if(NOT DEFINED MNN_SOURCE_DIR OR "${MNN_SOURCE_DIR}" STREQUAL "")
    message(FATAL_ERROR "MNN_SOURCE_DIR must point to the patched MNN 3.6.2 source tree")
endif()

set(CMAKE_ARCHIVE_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/lib")
foreach(OUTPUTCONFIG IN ITEMS DEBUG RELEASE RELWITHDEBINFO MINSIZEREL)
    set(CMAKE_ARCHIVE_OUTPUT_DIRECTORY_${OUTPUTCONFIG} "${CMAKE_BINARY_DIR}/lib")
endforeach()

set(MNN_BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(MNN_SEP_BUILD OFF CACHE BOOL "" FORCE)
set(MNN_LOW_MEMORY ON CACHE BOOL "" FORCE)
set(MNN_SUPPORT_TRANSFORMER_FUSE ON CACHE BOOL "" FORCE)
set(MNN_BUILD_TOOLS OFF CACHE BOOL "" FORCE)
set(MNN_BUILD_TRAIN OFF CACHE BOOL "" FORCE)
set(MNN_BUILD_DEMO OFF CACHE BOOL "" FORCE)
set(MNN_BUILD_CONVERTER OFF CACHE BOOL "" FORCE)
set(MNN_BUILD_TEST OFF CACHE BOOL "" FORCE)
set(MNN_BUILD_QUANTOOLS OFF CACHE BOOL "" FORCE)
set(MNN_BUILD_BENCHMARK OFF CACHE BOOL "" FORCE)
set(MNN_METAL OFF CACHE BOOL "" FORCE)
set(MNN_COREML OFF CACHE BOOL "" FORCE)
set(MNN_OPENCL OFF CACHE BOOL "" FORCE)
set(MNN_VULKAN OFF CACHE BOOL "" FORCE)
set(MNN_AAPL_FMWK OFF CACHE BOOL "" FORCE)

# Isolate MNN's embedded FlatBuffers namespace from other statically linked C++
# runtimes (such as onnxruntime / ort-sys) to prevent ODR / ABI collisions.
add_compile_definitions(flatbuffers=mnn_flatbuffers)

add_subdirectory("${MNN_SOURCE_DIR}" "${CMAKE_BINARY_DIR}/mnn-build" EXCLUDE_FROM_ALL)

add_library(stream_asr_native STATIC
    "${CMAKE_CURRENT_SOURCE_DIR}/vendor/stream-asr/stream_asr.cpp"
)
target_include_directories(stream_asr_native PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}/vendor/stream-asr"
    "${MNN_SOURCE_DIR}/include"
    "${MNN_SOURCE_DIR}/source"
)
target_link_libraries(stream_asr_native PUBLIC MNN)
