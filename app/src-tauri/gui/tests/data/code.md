The little script that opens the valve:

```python
import time

def water(bed, minutes):
    print(f"Watering {bed} for {minutes} minutes, and after that the rain barrel is measured again")
    valve.open(bed)
    time.sleep(minutes * 60)
    valve.close(bed)
```

```mermaid
graph TD;
  Rain --> Barrel;
  Barrel --> Beds;
```

It runs `water("south", 12)` at six in the morning.
