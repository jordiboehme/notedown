# Watering

```mermaid
graph TD
    A([Morning]) --> B{Rain today?}
    B -->|yes| C[Read a book (inside)]
    B -->|no| D[Water the beds]
    D --> E[(Rain barrel)]
```

The lamp in the shed:

```mermaid
sequenceDiagram
    participant M as Mia
    participant D as Door
    M->>D: open
    D-->>M: light on
    M->>M: look for the can
```
