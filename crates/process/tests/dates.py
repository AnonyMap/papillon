"""Independent UTC deadlines for the engine's relative waits."""
from calendar import monthrange
from datetime import datetime, timedelta, timezone
from random import Random
from zoneinfo import ZoneInfo

rng = Random(18124)
for name, changes in [
    ("America/New_York", [(3, 10, 2), (11, 3, 1)]),
    ("Europe/London", [(3, 31, 1), (10, 27, 1)]),
    ("Australia/Lord_Howe", [(10, 6, 2), (4, 7, 1)]),
]:
    zone = ZoneInfo(name)
    for unit in ("months", "days", "weeks", "hours", "minutes"):
        for i in range(51):
            n = rng.randint(1, 12)
            if i == 0:
                start, n = datetime(2023, 2, 28, 20), 1
            elif i <= 2:
                m, d, h = changes[i - 1]
                target = datetime(2024, m, d, h, 15 if h == 2 else 45)
                start, n = target - timedelta(days=1), 1
                if unit == "months":
                    start = target.replace(month=m - 1, day=min(d, monthrange(2024, m - 1)[1]))
            else:
                y, m = rng.randint(2022, 2026), rng.randint(1, 12)
                start = datetime(y, m, monthrange(y, m)[1], rng.randrange(24), rng.randrange(60))
            t = start.replace(tzinfo=zone).astimezone(timezone.utc)
            times = [int(t.timestamp())]
            for _ in range(4):
                if unit in ("hours", "minutes"):
                    t += timedelta(**{unit: n})
                else:
                    wall = t.astimezone(zone).replace(tzinfo=None, fold=0)
                    if unit == "months":
                        y, m = divmod(wall.year * 12 + wall.month - 1 + n, 12)
                        wall = wall.replace(year=y, month=m+1, day=min(wall.day, monthrange(y, m+1)[1]))
                    else:
                        wall += timedelta(**{unit: n})
                    t = wall.replace(tzinfo=zone).astimezone(timezone.utc)
                times.append(int(t.timestamp()))
            print(name, unit, n, *times)
