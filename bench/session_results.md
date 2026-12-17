# Whole-run token use: X against Laravel + Flutter

Every API call of each agent run, added up (`bench/session_usage.py`). Cost is in input-token units: uncached input 1, cache write 1.25 (2 for 1-hour writes), cache read 0.1, output 5.

| Run | Calls | Tools | Cache writes | Cache reads | Output | of it thinking | Cost | Final context | Code written (o200k) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Clinic app in X (blind) | 8 | 10 | 236,525 | 879,256 | 113,309 | 105,910 | 950,143 | 181,497 | 2,070 |
| Trendify comments in X (blind) | 4 | 4 | 263,972 | 237,918 | 140,042 | 130,980 | 1,053,977 | 203,100 | 2,684 |
| Clinic app in Laravel + Flutter (control, first attempt), not counted | 2 | 0 | 59,626 | 31,266 | 256,000 | 256,000 | 1,357,663 | 173,507 | 0 |
| Trendify comments in Laravel + Flutter (control, first attempt), not counted | 3 | 2 | 109,860 | 47,579 | 256,188 | 256,019 | 1,423,029 | 182,992 | 0 |
| Clinic app in Laravel + Flutter (control) | 41 | 127 | 190,428 | 4,475,934 | 258,080 | 202,667 | 1,976,110 | 190,342 | 19,192 |
| Trendify comments in Laravel + Flutter (control) | 12 | 15 | 284,764 | 1,485,668 | 163,059 | 141,841 | 1,319,843 | 232,882 | 8,320 |

| Task | X cost | Laravel + Flutter cost | Ratio | X output | L+F output | Ratio | X code | L+F code | Ratio |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Clinic app | 950,143 | 1,976,110 | 2.08× | 113,309 | 258,080 | 2.28× | 2,070 | 19,192 | 9.27× |
| Trendify comments | 1,053,977 | 1,319,843 | 1.25× | 140,042 | 163,059 | 1.16× | 2,684 | 8,320 | 3.1× |
| **Both** | **2,004,120** | **3,295,953** | **1.64×** | **253,351** | **421,139** | **1.66×** | **4,754** | **27,512** | **5.79×** |

Notes:
- Clinic app in X (blind): stopped by the usage limit after writing src/app.x and resumed about 3 hours later, so its cache had expired
- Trendify comments in X (blind): a second attempt with the same brief; the first was stopped twice by the usage limit before writing anything and is not counted
- Clinic app in Laravel + Flutter (control, first attempt): looped: each reply was 128,000 tokens of thinking, hit the output cap and was thrown away, so the agent started over; stopped when the app's process exited, with nothing written
- Trendify comments in Laravel + Flutter (control, first attempt): looped: each reply was 128,000 tokens of thinking, hit the output cap and was thrown away, so the agent started over; stopped when the app's process exited, with nothing written
- Clinic app in Laravel + Flutter (control): the brief adds rule 6 (write each file as soon as it is worked out; a reply holds about 128,000 tokens)
- Trendify comments in Laravel + Flutter (control): the brief adds rule 6 (write each file as soon as it is worked out; a reply holds about 128,000 tokens)
