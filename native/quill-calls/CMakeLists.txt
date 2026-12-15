# libquill_calls: Telegram's tgcalls behind Quill's C API (include/quill_calls.h).
# Built by scripts/build-tgcalls.sh, which passes the dependency locations.
# The tgcalls source list and compile definitions mirror Telegram Desktop's
# Telegram/cmake/lib_tgcalls.cmake at the pinned commit.
cmake_minimum_required(VERSION 3.21)
project(quill_calls LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
set(CMAKE_CXX_VISIBILITY_PRESET hidden)
set(CMAKE_VISIBILITY_INLINES_HIDDEN ON)
if (APPLE)
    enable_language(OBJC OBJCXX)
endif()
if (MSVC)
    # The static C runtime (/MT) throughout, as Telegram Desktop builds tg_owt
    # and its codecs on Windows: the DLL needs no VC++ runtime beside it.
    set(CMAKE_MSVC_RUNTIME_LIBRARY MultiThreaded)
endif()

set(QUILL_CALLS_DEPS "" CACHE PATH "Prefix with tg_owt, Opus, libvpx, OpenH264, libjpeg and rnnoise")
set(QUILL_CALLS_TGCALLS "" CACHE PATH "tgcalls checkout")
set(QUILL_CALLS_FFMPEG "" CACHE PATH "FFmpeg prefix (scripts/build-ffmpeg.sh)")
set(QUILL_CALLS_OPENSSL_INCLUDE "" CACHE PATH "OpenSSL 3 include directory")
set(QUILL_CALLS_FFMPEG_LIB "${QUILL_CALLS_FFMPEG}/lib" CACHE PATH
    "FFmpeg's link libraries (on Windows, MSVC import libraries for the MinGW-built DLLs)")
foreach (var QUILL_CALLS_DEPS QUILL_CALLS_TGCALLS QUILL_CALLS_FFMPEG QUILL_CALLS_OPENSSL_INCLUDE)
    if ("${${var}}" STREQUAL "")
        message(FATAL_ERROR "${var} is required; run scripts/build-tgcalls.sh")
    endif()
endforeach()

find_package(tg_owt REQUIRED PATHS ${QUILL_CALLS_DEPS} NO_DEFAULT_PATH)
if (WIN32)
    # Static OpenSSL and zlib, which the build script puts in the prefix
    # (Telegram Desktop links both statically on Windows too).
    set(qc_openssl ${QUILL_CALLS_DEPS}/lib/libssl.lib ${QUILL_CALLS_DEPS}/lib/libcrypto.lib)
    set(qc_zlib ${QUILL_CALLS_DEPS}/lib/zlib.lib)
else()
    find_package(OpenSSL 3 REQUIRED)
    find_package(ZLIB REQUIRED)
    set(qc_openssl OpenSSL::SSL OpenSSL::Crypto)
    set(qc_zlib ZLIB::ZLIB)
endif()

set(tgcalls_loc ${QUILL_CALLS_TGCALLS}/tgcalls)

set(tgcalls_sources
    Instance.cpp
    AudioDeviceHelper.cpp
    ChannelManager.cpp
    CodecSelectHelper.cpp
    CryptoHelper.cpp
    EncryptedConnection.cpp
    FakeAudioDeviceModule.cpp
    FieldTrialsConfig.cpp
    LogSinkImpl.cpp
    Message.cpp
    SctpDataChannelProviderInterfaceImpl.cpp
    StaticThreads.cpp
    ThreadLocalObject.cpp
    TurnCustomizerImpl.cpp
    VideoCaptureInterface.cpp
    VideoCaptureInterfaceImpl.cpp
    utils/gzip.cpp
    av1/Av1DeviceGate.cpp
    av1/Av1EncoderFallback.cpp
    av1/Av1Obu.cpp
    av1/Av1SendCodec.cpp
    av1/Av1TopLayerFactory.cpp
    av1/Av1TopStreamEncoder.cpp
    av1/Av1VideoCodecFactories.cpp
    av1/SvtAv1Encoder.cpp
    v2/ContentNegotiation.cpp
    v2/CustomDcSctpSocket.cpp
    v2/ExternalSignalingConnection.cpp
    v2/InstanceNetworking.cpp
    v2/InstanceV2Impl.cpp
    v2/InstanceV2ReferenceImpl.cpp
    v2/MtProtoDtlsTransport.cpp
    v2/NativeNetworkingImpl.cpp
    v2/RawTcpSocket.cpp
    v2/ReflectorPort.cpp
    v2/ReflectorRelayPortFactory.cpp
    v2/Signaling.cpp
    v2/SignalingConnection.cpp
    v2/SignalingEncryption.cpp
    v2/SignalingSctpConnection.cpp
    v2/SignalingTranslator.cpp
    v2/VideoStatsLog.cpp
    desktop_capturer/DesktopCaptureSource.cpp
    desktop_capturer/DesktopCaptureSourceHelper.cpp
    desktop_capturer/DesktopCaptureSourceManager.cpp
    group/GroupAudioCapturePostProcessor.cpp
    group/GroupAv1Decision.cpp
    group/GroupExternalAudio.cpp
    group/GroupFrameTransformer.cpp
    group/GroupInstanceCustomImpl.cpp
    group/GroupJoinPayloadInternal.cpp
    group/GroupNetworkManager.cpp
    group/GroupOpusDred.cpp
    group/GroupVideoPayloadTypes.cpp
    group/ScreencastSendParameters.cpp
    third-party/json11.cpp
)

if (APPLE)
    # tdesktop on macOS: the darwin platform layer minus the iOS camera and
    # Metal views, and none of platform/tdesktop.
    list(APPEND tgcalls_sources
        platform/darwin/Av1VideoToolboxDecoder.cpp
        platform/darwin/CustomSimulcastEncoderAdapter.cpp
        platform/darwin/DarwinInterface.mm
        platform/darwin/DarwinVideoSource.mm
        platform/darwin/DesktopSharingCapturer.mm
        platform/darwin/h265_nalu_rewriter.cc
        platform/darwin/objc_video_encoder_factory.mm
        platform/darwin/objc_video_decoder_factory.mm
        platform/darwin/RTCCodecSpecificInfoH265.mm
        platform/darwin/RTCH265ProfileLevelId.mm
        platform/darwin/TGCMIOCapturer.m
        platform/darwin/TGCMIODevice.mm
        platform/darwin/TGRTCCVPixelBuffer.mm
        platform/darwin/TGRTCDefaultVideoDecoderFactory.mm
        platform/darwin/TGRTCDefaultVideoEncoderFactory.mm
        platform/darwin/TGRTCVideoDecoderAV1.mm
        platform/darwin/TGRTCVideoDecoderH264.mm
        platform/darwin/TGRTCVideoDecoderH265.mm
        platform/darwin/TGRTCVideoEncoderH264.mm
        platform/darwin/TGRTCVideoEncoderH265.mm
        platform/darwin/VideoCameraCapturerMac.mm
        platform/darwin/VideoCapturerInterfaceImpl.mm
        platform/darwin/VideoCMIOCapture.mm
    )
else()
    list(APPEND tgcalls_sources
        platform/tdesktop/DesktopInterface.cpp
        platform/tdesktop/VideoCapturerInterfaceImpl.cpp
        platform/tdesktop/VideoCapturerTrackSource.cpp
        platform/tdesktop/VideoCameraCapturer.cpp
    )
endif()
list(TRANSFORM tgcalls_sources PREPEND ${tgcalls_loc}/)

set(quill_sources
    src/audio.cpp
    src/broadcast.cpp
    src/group.cpp
    src/p2p.cpp
    src/platform.cpp
    src/quill_calls.cpp
    src/video.cpp
    src/video_frame.cpp
)
if (APPLE)
    list(APPEND quill_sources src/platform_darwin.mm src/video_devices_darwin.mm)
    set(tgcalls_platform_interface ${tgcalls_loc}/platform/darwin/DarwinInterface.mm)
else()
    list(APPEND quill_sources src/platform_desktop.cpp src/video_devices_desktop.cpp)
    set(tgcalls_platform_interface ${tgcalls_loc}/platform/tdesktop/DesktopInterface.cpp)
endif()
# src/platform.cpp wraps tgcalls' platform layer and defines
# CreatePlatformInterface itself; tgcalls' definition is renamed.
set_source_files_properties(${tgcalls_platform_interface} PROPERTIES
    COMPILE_DEFINITIONS CreatePlatformInterface=CreateTgcallsPlatformInterface)

add_library(quill_calls SHARED
    ${quill_sources}
    ${tgcalls_sources}
)

target_include_directories(quill_calls
PUBLIC
    ${CMAKE_CURRENT_SOURCE_DIR}/include
PRIVATE
    ${QUILL_CALLS_TGCALLS}
    ${tgcalls_loc}
    ${QUILL_CALLS_DEPS}/include
    ${QUILL_CALLS_DEPS}/include/opus
    ${QUILL_CALLS_FFMPEG}/include
    ${QUILL_CALLS_OPENSSL_INCLUDE}
)

target_compile_definitions(quill_calls
PRIVATE
    QUILL_CALLS_BUILD
    TGCALLS_USE_STD_OPTIONAL
    TGCALLS_ENABLE_OPUS_DRED
    TGCALLS_AV1_DECODE_ONLY=1
    WEBRTC_APP_TDESKTOP
    RTC_ENABLE_H265
    RTC_ENABLE_VP9
)

if (APPLE)
    target_compile_options(quill_calls PRIVATE
        $<$<COMPILE_LANGUAGE:OBJC,OBJCXX>:-fobjc-arc>
        # AppleClang 17 (Xcode 16) requires ABSL_NULLABILITY_COMPATIBLE on the
        # first declaration of webrtc::scoped_refptr; ensure api/scoped_refptr.h
        # is seen before any forward declaration in tgcalls headers.
        $<$<COMPILE_LANGUAGE:CXX,OBJCXX>:SHELL:-include api/scoped_refptr.h>
    )
endif()
if (MSVC)
    # Telegram Desktop's Windows options for tgcalls (cmake_helpers
    # options_win.cmake), with fewer warnings and none as errors.
    target_compile_definitions(quill_calls PRIVATE
        WIN32_LEAN_AND_MEAN
        NOMINMAX
        UNICODE
        _UNICODE
        _WINDOWS
        _SCL_SECURE_NO_WARNINGS
    )
    target_compile_options(quill_calls PRIVATE
        /utf-8
        /EHsc
        /bigobj
        /W1
        $<$<COMPILE_LANGUAGE:CXX>:/permissive- /Zc:__cplusplus>
    )
else()
    target_compile_options(quill_calls PRIVATE
        -Wno-deprecated-volatile
        -Wno-deprecated-declarations
        -Wno-unused-function
        $<$<CXX_COMPILER_ID:Clang,AppleClang>:-Wno-ambiguous-reversed-operator -Wno-unqualified-std-cast-call>
    )
endif()

find_library(FFMPEG_AVCODEC avcodec PATHS ${QUILL_CALLS_FFMPEG_LIB} NO_DEFAULT_PATH REQUIRED)
find_library(FFMPEG_AVFORMAT avformat PATHS ${QUILL_CALLS_FFMPEG_LIB} NO_DEFAULT_PATH REQUIRED)
find_library(FFMPEG_AVUTIL avutil PATHS ${QUILL_CALLS_FFMPEG_LIB} NO_DEFAULT_PATH REQUIRED)
find_library(FFMPEG_SWRESAMPLE swresample PATHS ${QUILL_CALLS_FFMPEG_LIB} NO_DEFAULT_PATH REQUIRED)
find_library(FFMPEG_SWSCALE swscale PATHS ${QUILL_CALLS_FFMPEG_LIB} NO_DEFAULT_PATH REQUIRED)

# The codecs the build script installs: libNAME.a, or NAME.lib with MSVC.
set(qc_codecs "")
foreach (name opus dav1d vpx openh264 jpeg rnnoise)
    list(APPEND qc_codecs
        ${QUILL_CALLS_DEPS}/lib/${CMAKE_STATIC_LIBRARY_PREFIX}${name}${CMAKE_STATIC_LIBRARY_SUFFIX})
endforeach()

target_link_libraries(quill_calls
PRIVATE
    tg_owt::tg_owt
    ${qc_codecs}
    ${FFMPEG_AVFORMAT}
    ${FFMPEG_AVCODEC}
    ${FFMPEG_SWRESAMPLE}
    ${FFMPEG_SWSCALE}
    ${FFMPEG_AVUTIL}
    ${qc_openssl}
    ${qc_zlib}
)

if (APPLE)
    target_link_libraries(quill_calls PRIVATE
        "-framework AVFoundation"
        "-framework AudioToolbox"
        "-framework CoreAudio"
        "-framework CoreMedia"
        "-framework CoreVideo"
        "-framework CoreMediaIO"
        "-framework VideoToolbox"
        "-framework Foundation"
        "-framework AppKit"
        "-framework IOSurface"
        "-framework Metal"
        "-framework ScreenCaptureKit"
        "-framework ApplicationServices"
    )
    # Everything we link statically stays private; only qc_* is exported.
    target_link_options(quill_calls PRIVATE "-Wl,-exported_symbol,_qc_*")
    # FFmpeg ships next to the library, so it is found from there.
    set_target_properties(quill_calls PROPERTIES
        INSTALL_NAME_DIR "@rpath"
        INSTALL_RPATH "@loader_path"
        BUILD_WITH_INSTALL_RPATH ON)
elseif (WIN32)
    # Only qc_* leaves the DLL: quill_calls.h marks those dllexport, and
    # nothing linked in statically exports anything (rnnoise is built
    # without its dllexport). FFmpeg's DLLs are found beside this one.
    target_link_libraries(quill_calls PRIVATE
        advapi32 bcrypt crypt32 d3d11 dwmapi dxgi gdi32 iphlpapi ole32
        oleaut32 secur32 shcore shell32 strmiids user32 uuid winmm ws2_32
    )
else()
    find_package(Threads REQUIRED)
    # tg_owt's X11 and portal (GLib) capture code, as tdesktop links it on
    # Linux; PipeWire itself is loaded with dlopen.
    find_package(PkgConfig REQUIRED)
    pkg_check_modules(QC_SYSTEM REQUIRED IMPORTED_TARGET
        gio-2.0 gobject-2.0 glib-2.0
        x11 xcomposite xdamage xext xfixes xrandr xrender xtst)
    target_link_libraries(quill_calls PRIVATE Threads::Threads PkgConfig::QC_SYSTEM ${CMAKE_DL_LIBS})
    # Everything we link statically stays private; only qc_* is exported.
    target_link_options(quill_calls PRIVATE
        -Wl,--exclude-libs,ALL
        -Wl,--no-undefined
        -Wl,--version-script=${CMAKE_CURRENT_SOURCE_DIR}/exports.map)
    set_target_properties(quill_calls PROPERTIES LINK_DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/exports.map)
    set_target_properties(quill_calls PROPERTIES
        INSTALL_RPATH "$ORIGIN"
        BUILD_WITH_INSTALL_RPATH ON)
endif()

# The Windows DLL goes to lib/ too, where the loader and the tests look.
install(TARGETS quill_calls LIBRARY DESTINATION lib RUNTIME DESTINATION lib ARCHIVE DESTINATION lib)
install(FILES include/quill_calls.h DESTINATION include)
