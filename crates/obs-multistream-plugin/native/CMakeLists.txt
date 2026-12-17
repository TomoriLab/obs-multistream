cmake_minimum_required(VERSION 3.24)
project(obs_multistream_qt LANGUAGES CXX)
find_package(libobs 33 CONFIG REQUIRED)
find_package(obs-frontend-api CONFIG REQUIRED)
find_package(Qt6 6.5 CONFIG REQUIRED COMPONENTS Widgets Network)

add_library(oms_bridge STATIC presentation/dock.cpp obs/capture.cpp obs/nvenc_devices.cpp obs/vaapi_devices.cpp network/resolve.cpp)
set_target_properties(oms_bridge PROPERTIES AUTOMOC ON POSITION_INDEPENDENT_CODE ON CXX_VISIBILITY_PRESET hidden)
target_compile_features(oms_bridge PRIVATE cxx_std_20)
target_link_libraries(oms_bridge PRIVATE OBS::libobs OBS::obs-frontend-api Qt6::Widgets Qt6::Network)
if(MSVC)
  target_compile_options(oms_bridge PRIVATE /utf-8 /EHsc)
endif()

# Pass the installed SDK's actual link files to rustc, including MSVC import libraries.
file(GENERATE OUTPUT "${CMAKE_CURRENT_BINARY_DIR}/link-$<CONFIG>.txt"
  CONTENT "$<TARGET_FILE:oms_bridge>
$<TARGET_LINKER_FILE:OBS::libobs>
$<TARGET_LINKER_FILE:OBS::obs-frontend-api>
$<TARGET_LINKER_FILE:Qt6::Widgets>
$<TARGET_LINKER_FILE:Qt6::Gui>
$<TARGET_LINKER_FILE:Qt6::Network>
$<TARGET_LINKER_FILE:Qt6::Core>
")
