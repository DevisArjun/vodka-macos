"""Request a bounded batch from a running --play process without starting Wine."""
from pathlib import Path
import sys
import time


def request(home, now):
    log = max(home.glob("play-*.log"), default=None)
    if log is None or now - log.stat().st_mtime > 10:
        raise ValueError("No recent play log. Start VODKA first.")
    with log.open("rb") as stream:
        if not any(b"pipelines: live prewarm available" in line for line in stream):
            raise ValueError("This session has no live prewarm hook. Available after the next updated launch.")
    marker = log.with_suffix(".warm")
    marker.touch(exist_ok=False)
    return marker


if __name__ == "__main__":
    try:
        folder = Path.home()/".cache/vodka-macos/translator-comparison/.play/crossarch"
        marker = request(folder, time.time())
        for _ in range(30):
            time.sleep(0.1)
            if not marker.exists():
                print("VODKA accepted the request. Up to 16 pipelines can queue over 30 seconds.")
                break
        else:
            sys.exit("Request pending. No response from VODKA yet.")
    except FileExistsError:
        sys.exit("A request is already pending.")
    except (OSError, ValueError) as exc:
        sys.exit(str(exc))
