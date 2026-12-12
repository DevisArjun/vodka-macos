// Run under the same Wine prefix and XInput API as the VODKA gamepad backend.
#include <windows.h>
#include <xinput.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    int duration = argc > 1 ? atoi(argv[1]) : 5;
    if (duration < 1 || duration > 120) return 2;
    DWORD start = GetTickCount(), last[4] = {0};
    int present[4] = {0}, seen = 0;
    unsigned buttons = 0, axes = 0;
    do {
        for (DWORD i = 0; i < XUSER_MAX_COUNT; ++i) {
            XINPUT_STATE state = {0};
            if (XInputGetState(i, &state) != ERROR_SUCCESS) {
                if (present[i]) printf("slot %lu disconnected\n", i);
                present[i] = 0;
                continue;
            }
            if (!present[i]) {
                printf("slot %lu connected\n", i);
                present[i] = seen = 1;
            }
            XINPUT_GAMEPAD p = state.Gamepad;
            unsigned moved = (abs(p.sThumbLX) > 9000 || abs(p.sThumbLY) > 9000)
                | ((abs(p.sThumbRX) > 9000 || abs(p.sThumbRY) > 9000) << 1)
                | ((p.bLeftTrigger > 30) << 2) | ((p.bRightTrigger > 30) << 3);
            if (last[i] != p.wButtons || (moved & ~axes)) {
                printf("slot %lu buttons=%04x left=%d,%d right=%d,%d triggers=%d,%d\n", i,
                    p.wButtons, p.sThumbLX, p.sThumbLY, p.sThumbRX, p.sThumbRY, p.bLeftTrigger, p.bRightTrigger);
                last[i] = p.wButtons;
            }
            axes |= moved;
            buttons |= p.wButtons;
        }
        fflush(stdout);
        Sleep(10);
    } while (GetTickCount() - start < (DWORD)duration * 1000);
    printf("XInput connected=%d buttons=%04x left=%d right=%d ZL=%d ZR=%d\n",
           seen, buttons, axes & 1, !!(axes & 2), !!(axes & 4), !!(axes & 8));
    return seen ? 0 : 1;
}
