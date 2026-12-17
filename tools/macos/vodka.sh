#!/bin/sh
# Build the Windows CLI and forward arguments to it under Wine.
set -eu
_vodka_dxr_was_set="${D3DM_SUPPORT_DXR:+1}"
. "$(dirname "$0")/env.sh"
if [ "${VODKA_SKIP_BUILD:-0}" != 1 ]; then
    "$ROOT/tools/macos/build.sh"
fi
bin="$ROOT/target/$TARGET/${VODKA_PROFILE:-release}"
if [ -n "${VODKA_COMPARE_TRANSLATOR:-}" ] && [ -n "${VODKA_COMPARE_BIN:-}" ]; then
    bin="$VODKA_COMPARE_BIN"
fi
windows() { printf 'Z:%s' "$1" | tr / '\134'; }
mkdir -p "$LARP_MACOS_HOME/cache/d3dmetal-$metal_version/pipelines" "$LARP_MACOS_HOME/data"
export LARP_CACHE_DIR="${LARP_CACHE_DIR:-$(windows "$LARP_MACOS_HOME/cache/d3dmetal-$metal_version")}"
export LARP_DATA_DIR="${LARP_DATA_DIR:-$(windows "$LARP_MACOS_HOME/data")}"
export LARP_SHADER_REPLACE="${LARP_SHADER_REPLACE:-$(windows "$ROOT/target/shader-replace")}"

mem_bytes="${VODKA_MACOS_MEM_BYTES:-$(sysctl -n hw.memsize 2>/dev/null || echo 0)}"
case "$mem_bytes" in
    ''|*[!0-9]*) mem_bytes=0 ;;
esac
mem_gb=$((mem_bytes / 1073741824))

if [ "${1:-}" = run ]; then
    # Insert defaults before any title arguments following "--".
    console=series-s
    has_stream_budget=0
    for arg do
        case "$arg" in
            --console|--console=*) console= ;;
            --stream-budget|--stream-budget=*) has_stream_budget=1 ;;
            --) break ;;
        esac
    done
    if [ -z "${VODKA_COMPARE_TRANSLATOR:-}" ] && [ "$mem_gb" -gt 0 ] && [ "$mem_gb" -le 18 ] && [ "$has_stream_budget" -eq 0 ] && [ "${VODKA_STREAM_BUDGET:-3840}" != 0 ]; then
        stream_budget="${VODKA_STREAM_BUDGET:-3840}"
        shift
        set -- run ${console:+--console "$console"} --stream-budget "$stream_budget" "$@"
    elif [ -n "$console" ]; then
        shift
        set -- run --console "$console" "$@"
    fi
fi
if [ "${1:-}" = prewarm ]; then
    # Include containers captured in previous runs. The scanner deduplicates
    # these against the unpacked game and any packed SGD5 records.
    set -- prepare-shaders --pipelines "$2" "$LARP_CACHE_DIR\pipelines\created-shaders.bin"
fi
if [ "${1:-}" = run ] || [ "${1:-}" = prepare-shaders ]; then
    # CrossOver resolves the stock server relative to its signed loader.
    # Opt in to the indexed server for the VODKA prefix only.
    server="$ROOT/target/macos/wine-view-tree/build/server/wineserver"
    if [ "${VODKA_VIEW_TREE:-0}" = 1 ] && [ -x "$server" ] &&
        [ "$WINEPREFIX" = "$LARP_MACOS_HOME/wineprefix" ] &&
        [ "$("$WINE" --version)" = wine-11.0-8726-g2e2f5fca349 ]; then
        if "$server" -p10; then
            echo "VODKA started the indexed Wine server for this prefix" >&2
        elif [ "$?" = 2 ]; then
            echo "VODKA reusing the active Wine server for this prefix" >&2
        else
            echo "Indexed Wine server could not start" >&2
            exit 1
        fi
    fi
    # On the M5 Pro with GPTK 4.0b3, Metal 4 queue faults stopped
    # presentation in the world. Metal 3 retains DXR and MetalFX.
    export D3DM_MTL4="${D3DM_MTL4:-0}"
    # A successful resource creation alone doesn't prove the SRV reads
    # the right bits. Test in a separate process before entering the title.
    case "${1:-}/${LARP_MACOS_LIGHTING_VIEWS:-auto}/$D3DM_MTL4" in
        # The verified result includes the selected D3DM_MTL4 value.
        run/auto/0|run/auto/1)
            if /usr/bin/python3 -B "$ROOT/tools/macos/lighting.py" "$WINE_LIB"; then
                export LARP_MACOS_LIGHTING_VIEWS=extended
            else
                echo "Packed lighting unverified. Keeping the regular texture copies." >&2
                export LARP_MACOS_LIGHTING_VIEWS=0
            fi
            ;;
        run/1/*|run/extended/*)
            if ! sh "$ROOT/tools/macos/probe.sh" --lighting; then
                echo "Packed lighting check failed. Keeping the regular texture copies." >&2
                export LARP_MACOS_LIGHTING_VIEWS=0
            fi
            ;;
    esac
    # A frozen relay can be followed by a title exception at 20 s.
    # Leave room for the bounded suspend callbacks before that point.
    export LARP_CARD_WAIT_BOUND_S="${LARP_CARD_WAIT_BOUND_S:-15}"
    echo "VODKA requested D3DM_MTL4=$D3DM_MTL4, GPU wait bound ${LARP_CARD_WAIT_BOUND_S}s" >&2
    # Size memory caches, concurrency, and RT conservatively on <= 18 GiB unified
    # memory Macs so macOS doesn't swap or force emergency mip thinning.
    if [ "$mem_gb" -gt 0 ] && [ "$mem_gb" -le 18 ]; then
        export LARP_ARENA_KEEP="${LARP_ARENA_KEEP:-128}"
        export LARP_KEPT_MIPS_MB="${LARP_KEPT_MIPS_MB:-256}"
        export LARP_INFLATE_CACHE_MB="${LARP_INFLATE_CACHE_MB:-64}"
        export LARP_DSTORAGE_STAGING_MB="${LARP_DSTORAGE_STAGING_MB:-128}"
        export LARP_DSTORAGE_WORKERS="${LARP_DSTORAGE_WORKERS:-3}"
        export LARP_SUBRENDER_WORKERS="${LARP_SUBRENDER_WORKERS:-3}"
        export LARP_IN_WORLD_PIPELINE_WORKERS="${LARP_IN_WORLD_PIPELINE_WORKERS:-3}"
        export LARP_STREAMED_DISCARD="${LARP_STREAMED_DISCARD:-1}"
        export LARP_RT="${LARP_RT:-off}"
    elif [ "$mem_gb" -gt 18 ] && [ "$mem_gb" -le 28 ]; then
        export LARP_ARENA_KEEP="${LARP_ARENA_KEEP:-256}"
        export LARP_KEPT_MIPS_MB="${LARP_KEPT_MIPS_MB:-512}"
        export LARP_INFLATE_CACHE_MB="${LARP_INFLATE_CACHE_MB:-128}"
        export LARP_DSTORAGE_STAGING_MB="${LARP_DSTORAGE_STAGING_MB:-192}"
        export LARP_DSTORAGE_WORKERS="${LARP_DSTORAGE_WORKERS:-4}"
        export LARP_SUBRENDER_WORKERS="${LARP_SUBRENDER_WORKERS:-4}"
        export LARP_IN_WORLD_PIPELINE_WORKERS="${LARP_IN_WORLD_PIPELINE_WORKERS:-4}"
        export LARP_STREAMED_DISCARD="${LARP_STREAMED_DISCARD:-0}"
        export LARP_RT="${LARP_RT:-hardware}"
    else
        export LARP_ARENA_KEEP="${LARP_ARENA_KEEP:-1024}"
        export LARP_KEPT_MIPS_MB="${LARP_KEPT_MIPS_MB:-1024}"
        export LARP_INFLATE_CACHE_MB="${LARP_INFLATE_CACHE_MB:-256}"
        export LARP_DSTORAGE_STAGING_MB="${LARP_DSTORAGE_STAGING_MB:-256}"
        export LARP_DSTORAGE_WORKERS="${LARP_DSTORAGE_WORKERS:-6}"
        export LARP_SUBRENDER_WORKERS="${LARP_SUBRENDER_WORKERS:-5}"
        export LARP_IN_WORLD_PIPELINE_WORKERS="${LARP_IN_WORLD_PIPELINE_WORKERS:-6}"
        export LARP_STREAMED_DISCARD="${LARP_STREAMED_DISCARD:-0}"
        export LARP_RT="${LARP_RT:-hardware}"
    fi
    if [ "${LARP_RT:-off}" = off ] && [ -z "${_vodka_dxr_was_set}" ]; then
        export D3DM_SUPPORT_DXR=0
    fi
    echo "VODKA macOS memory profile: ${mem_gb} GiB RAM (RT=$LARP_RT, arena_keep=${LARP_ARENA_KEEP}MB, kept_mips=${LARP_KEPT_MIPS_MB}MB, discard=$LARP_STREAMED_DISCARD)" >&2
    # These settings loaded both save profiles after repeated streaming
    # crashes. Keep them independently overridable for controlled tests.
    export LARP_INFLATE="${LARP_INFLATE:-zlib}"
    export LARP_WAIT_PIPELINES="${LARP_WAIT_PIPELINES:-1}"
    export LARP_COALESCE_SENDS="${LARP_COALESCE_SENDS:-0}"
    export LARP_LAZY_PIPELINES="${LARP_LAZY_PIPELINES:-1}"
    # Upstream Wave 2 & macOS scheduling defaults (each independently overridable).
    export LARP_SUBMIT_AHEAD="${LARP_SUBMIT_AHEAD:-1}"
    export LARP_HEAP_DIRECT="${LARP_HEAP_DIRECT:-1}"
    export LARP_OBJECT_DIRECT="${LARP_OBJECT_DIRECT:-1}"
    export LARP_MACOS_FRAME_PRIORITY="${LARP_MACOS_FRAME_PRIORITY:-1}"
    export LARP_TITLE_PRIORITY_MAX="${LARP_TITLE_PRIORITY_MAX:-1}"
    export LARP_MACOS_STEREO="${LARP_MACOS_STEREO:-0}"
    export LARP_AUDIO_BUFFER_MS="${LARP_AUDIO_BUFFER_MS:-120}"
    export LARP_AUDIO_TIMING="${LARP_AUDIO_TIMING:-1}"
    export LARP_WEATHER_FIX="${LARP_WEATHER_FIX:-1}"
    export LARP_RAIN_FIX="${LARP_RAIN_FIX:-1}"
    export LARP_VSYNC="${LARP_VSYNC:-1}"
    # Upstream RT guards. Avoid walking structures before their first build
    # and bound indirect lighting arguments on the GPU before dispatch.
    export LARP_DROP_UNBUILT_RT="${LARP_DROP_UNBUILT_RT:-1}"
    export LARP_GUARD_RT_DISPATCH="${LARP_GUARD_RT_DISPATCH:-1}"
    export LARP_RESOLUTION="${LARP_RESOLUTION:-1920x1080}"
    export LARP_DISPLAY_MODE="${LARP_DISPLAY_MODE:-windowed}"
    export LARP_FRAME_RATE="${LARP_FRAME_RATE:-30}"
    export D3DM_ENABLE_METALFX="${D3DM_ENABLE_METALFX:-1}"
    if [ "$D3DM_ENABLE_METALFX" = 1 ]; then
        export LARP_UPSCALER="${LARP_UPSCALER:-dlss}"
        export LARP_UPSCALER_SCALE="${LARP_UPSCALER_SCALE:-0.66666667}"
        # Keep upscaled textures sharp at lower internal render scales.
        export LARP_MIP_BIAS="${LARP_MIP_BIAS:-auto}"
        export LARP_FRAME_GENERATOR="${LARP_FRAME_GENERATOR:-dlss}"
        export LARP_FRAME_GENERATION="${LARP_FRAME_GENERATION:-2x}"
        case "$LARP_FRAME_GENERATION" in
            3x|4x) export LARP_MVFG_FALLBACK="${LARP_MVFG_FALLBACK:-1}" ;;
        esac
        # Fuse the scene copy and HUD blend on eligible 2x SDR frames.
        # The presenter falls back if the format, layout or pipeline differs.
        # Sample the 4K HUD once for both pictures. The presenter keeps
        # full precision for the four-texel blends at 1080p.
        if [ "$LARP_RESOLUTION" = 1280x720 ] || [ "$LARP_RESOLUTION" = 1920x1080 ]; then
            export LARP_MACOS_COMPOSITE="${LARP_MACOS_COMPOSITE:-compact}"
        else
            export LARP_MACOS_COMPOSITE="${LARP_MACOS_COMPOSITE:-1}"
        fi
        vodka_ngx_markers "$bin"
        export WINEDLLOVERRIDES="nvngx=b;$WINEDLLOVERRIDES"
    elif [ "$D3DM_ENABLE_METALFX" = 0 ]; then
        # Ensure the fallback also wins over saved DLSS preferences.
        export LARP_UPSCALER="${LARP_UPSCALER:-off}"
        export LARP_FRAME_GENERATION="${LARP_FRAME_GENERATION:-off}"
    fi
    if [ "${1:-}" = run ] && [ -n "${VODKA_FSR4:-}" ] && [ "$VODKA_FSR4" != off ]; then
        if [ "$D3DM_ENABLE_METALFX" != 1 ]; then
            echo "VODKA --fsr4 requires D3DM_ENABLE_METALFX=1." >&2
            exit 1
        fi
        fsr4_env="$(
            /usr/bin/python3 -B "$ROOT/tools/macos/fsr4.py" \
                --mode "$VODKA_FSR4" \
                --gptk "$WINE_LIB" \
                --home "$LARP_MACOS_HOME" \
                --resolution "$LARP_RESOLUTION" \
                --cx-root "${CX_ROOT:-}" \
                --source "${VODKA_FSR4_SRC:-}"
        )"
        eval "$fsr4_env"
    fi
    # Reuse only a known x64 compiler. Wine's built-in FXC rejects the
    # indirect clamp and the packed-index shader for ray tracing.
    compiler="${VODKA_FXC:-$LARP_MACOS_HOME/bin/d3dcompiler_47.dll}"
    if [ -z "${VODKA_FXC:-}" ] && [ ! -f "$compiler" ]; then
        compiler="$ROOT/../zzoko-larp-macos/macos/preload/d3dcompiler_47.dll"
    fi
    command_fxc() {
        shasum -a 256 "$1" | cut -d' ' -f1
    }
    trusted_fxc() {
        [ -f "$1" ] || return 1
        case "$(command_fxc "$1")" in
            33e3aa69151c9094153924c1e9b4b44faeb221d185947f92e4910cc1c4e6f801|4432bbd1a390874f3f0a503d45cc48d346abc3a8c0213c289f4b615bf0ee84f3) return 0 ;;
            *) return 1 ;;
        esac
    }
    if [ ! -e "$bin/d3dcompiler_47.dll" ] && trusted_fxc "$compiler"; then
        cp -n "$compiler" "$bin/d3dcompiler_47.dll"
    fi
    if trusted_fxc "$bin/d3dcompiler_47.dll"; then
        export WINEDLLOVERRIDES="d3dcompiler_47=n,b;$WINEDLLOVERRIDES"
    else
        echo 'Missing or unrecognized d3dcompiler_47.dll. Run ./start-macos.sh --setup.' >&2
        exit 1
    fi
fi
if [ "${1:-}" = run ]; then
    # Keep Apple's optional HUD separate from F9 and the interval log.
    if [ "${MTL_HUD_ENABLED:-0}" = 1 ] && [ -z "${MTL_HUD_CONFIG_FILE:-}" ]; then
        export MTL_HUD_SCALE="${MTL_HUD_SCALE:-0.13}"
        export MTL_HUD_OPACITY="${MTL_HUD_OPACITY:-0.7}"
        export MTL_HUD_ELEMENTS="${MTL_HUD_ELEMENTS:-fps,gputime,frameinterval}"
        export MTL_HUD_ALIGNMENT="${MTL_HUD_ALIGNMENT:-topright}"
    fi
    . "$ROOT/tools/macos/pad.sh"
    vodka_start_pad || echo 'Switch Pro helper unavailable. Continuing with Wine input.' >&2
fi
for arg do
    shift
    case "$arg" in
        /*) arg="$(windows "$arg")" ;;
    esac
    set -- "$@" "$arg"
done
vodka_exec_wine "$bin/vodka.exe" "$@"
