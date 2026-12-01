cmake_minimum_required(VERSION 3.19)
project(BluefinVegaConnect LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
find_package(turbomoduleAPI CONFIG REQUIRED)
find_package(Threads REQUIRED)

# Supply the exact-source PIC static library through the qualified package
# inputs. The app build does not invoke Cargo or fetch native inputs.
set(BLUEFIN_CONNECT_ARCHIVE "$ENV{BLUEFIN_VEGA_CONNECT_ARCHIVE}" CACHE FILEPATH
    "Approved Vega-target build of libbluefin_universal.a")
if(NOT IS_ABSOLUTE "${BLUEFIN_CONNECT_ARCHIVE}" OR NOT EXISTS "${BLUEFIN_CONNECT_ARCHIVE}"
    OR NOT BLUEFIN_CONNECT_ARCHIVE MATCHES "/libbluefin_universal\\.a$")
  message(FATAL_ERROR "Bluefin Vega Connect requires an admitted libbluefin_universal.a")
endif()

add_library(bluefin_connect STATIC IMPORTED)
set_target_properties(bluefin_connect PROPERTIES IMPORTED_LOCATION "${BLUEFIN_CONNECT_ARCHIVE}")

kepler_add_turbo_module_library(BluefinVegaConnect kepler/ConnectModule.cpp)
target_link_libraries(BluefinVegaConnect PRIVATE bluefin_connect Threads::Threads ${CMAKE_DL_LIBS} m)
install(TARGETS BluefinVegaConnect LIBRARY DESTINATION lib)
