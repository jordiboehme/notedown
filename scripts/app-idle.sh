#!/usr/bin/env bash
# Measure what a running Mac app costs while nobody uses it: its CPU time, its wakeups and, at the
# end, its memory footprint.
# The CPU time also has the helper programs that ended meanwhile, each with all the time it used,
# also from before the measurement. The wakeups and the footprint are those of the app alone.
# Helper programs that still run (the server and the pipeline of Notedown) are in no number:
# measure each with its own pid. The script starts and stops nothing.
# Usage: scripts/app-idle.sh <pid> [seconds]   (600 seconds without a number, 10 for a quick look)
set -euo pipefail

usage() {
  echo "usage: scripts/app-idle.sh <pid> [seconds]" >&2
  exit 2
}

if [ $# -lt 1 ] || [ $# -gt 2 ]; then
  usage
fi
pid="$1"
seconds="${2:-600}"
[[ "$pid" =~ ^[1-9][0-9]{0,8}$ && "$seconds" =~ ^[1-9][0-9]{0,5}$ ]] || usage
if [ "$(uname -s)" != Darwin ]; then
  echo "app-idle: this script reads the counters of macOS and works only there" >&2
  exit 1
fi

# ps -S does not count ended children on macOS 27, so the counters come from proc_pid_rusage.
/usr/bin/python3 -I - "$pid" "$seconds" <<'PY'
import ctypes
import errno
import sys
import time

pid, seconds = int(sys.argv[1]), int(sys.argv[2])
lib = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True)

RUSAGE_INFO_V1 = 1
COUNTERS = (
    "user_time system_time pkg_idle_wkups interrupt_wkups pageins wired_size resident_size "
    "phys_footprint proc_start_abstime proc_exit_abstime child_user_time child_system_time "
    "child_pkg_idle_wkups child_interrupt_wkups child_pageins child_elapsed_abstime"
).split()


class RusageInfoV1(ctypes.Structure):
    """rusage_info_v1 of <sys/resource.h>. The first version with the ended children."""

    _fields_ = [("uuid", ctypes.c_uint8 * 16)] + [(n, ctypes.c_uint64) for n in COUNTERS]


class Timebase(ctypes.Structure):
    _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]


lib.proc_pid_rusage.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
lib.proc_pid_rusage.restype = ctypes.c_int
timebase = Timebase()
if lib.mach_timebase_info(ctypes.byref(timebase)) != 0 or timebase.denom == 0:
    sys.exit("app-idle: the time unit of this Mac is not known")


def in_seconds(units):
    """The times are in mach time units: 125/3 ns each on Apple silicon, 1 ns on Intel."""
    return units * timebase.numer / timebase.denom / 1e9


def read(gone):
    info = RusageInfoV1()
    if lib.proc_pid_rusage(pid, RUSAGE_INFO_V1, ctypes.byref(info)) != 0:
        code = ctypes.get_errno()
        if code == errno.ESRCH:
            sys.exit(f"app-idle: {gone}")
        if code == errno.EPERM:
            sys.exit(f"app-idle: process {pid} belongs to another user")
        sys.exit(f"app-idle: the counters of process {pid} cannot be read: {errno.errorcode.get(code, code)}")
    if info.proc_exit_abstime != 0:
        sys.exit(f"app-idle: {gone}")
    return info


ended = f"process {pid} ended during the measurement, so there are no numbers"
first = read(f"there is no process {pid}")
start = time.monotonic()
while True:
    left = start + seconds - time.monotonic()
    if left <= 0:
        break
    time.sleep(min(left, 1.0))
    # Says at once when it ended, and does not measure another process that got its pid.
    last = read(ended)
    if last.proc_start_abstime != first.proc_start_abstime:
        sys.exit(f"app-idle: {ended}")
took = time.monotonic() - start


def grew(*names):
    return sum(getattr(last, name) - getattr(first, name) for name in names)


own = in_seconds(grew("user_time", "system_time"))
helpers = in_seconds(grew("child_user_time", "child_system_time"))
print(f"measured:       {took:.1f} s of process {pid}")
print(f"CPU:            {100 * (own + helpers) / took:.3f} % ({own + helpers:.3f} s)")
print(f"  the app:      {100 * own / took:.3f} % ({own:.3f} s)")
print(f"  helpers:      {100 * helpers / took:.3f} % ({helpers:.3f} s)")
print(f"idle wakeups:   {grew('pkg_idle_wkups') / took:.2f} per second (the processor slept)")
print(f"wakeups:        {grew('interrupt_wkups') / took:.2f} per second (by an interrupt or a timer)")
PY

# "name [pid]: 64-bit    Footprint: 1234 KB (16384 bytes per page)"
if ! report="$(footprint "$pid" 2>&1)"; then
  echo "app-idle: the footprint of process $pid cannot be read: $report" >&2
  exit 1
fi
line="$(sed -n 's/.*Footprint: \(.*\) (.*/\1/p' <<<"$report" | head -n 1)"
if [ -z "$line" ]; then
  echo "app-idle: footprint did not name the footprint of process $pid" >&2
  exit 1
fi
echo "footprint:      $line"
