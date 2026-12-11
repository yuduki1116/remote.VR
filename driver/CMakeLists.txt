cmake_minimum_required(VERSION 3.15)
project(driver_vros CXX)
set(CMAKE_CXX_STANDARD 17)
set(OPENVR_DIR "" CACHE PATH "Path to a checkout of ValveSoftware/openvr")
if(NOT OPENVR_DIR)
  message(FATAL_ERROR "OPENVR_DIR を指定してください (例: -DOPENVR_DIR=C:/openvr)")
endif()
add_library(driver_vros SHARED driver_vros.cpp)
target_include_directories(driver_vros PRIVATE ${OPENVR_DIR}/headers)
if(WIN32)
  target_link_libraries(driver_vros PRIVATE ws2_32)
endif()
set(OUT_DIR ${CMAKE_CURRENT_SOURCE_DIR}/vros/bin/win64)
set_target_properties(driver_vros PROPERTIES
  PREFIX ""
  RUNTIME_OUTPUT_DIRECTORY ${OUT_DIR}
  RUNTIME_OUTPUT_DIRECTORY_RELEASE ${OUT_DIR}
  RUNTIME_OUTPUT_DIRECTORY_DEBUG ${OUT_DIR}
  LIBRARY_OUTPUT_DIRECTORY ${OUT_DIR})
