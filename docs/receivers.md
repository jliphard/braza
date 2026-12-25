# Receivers that have worked

Public KiwiSDR receivers that someone on the project has recorded from, and what the recording showed. Use it to pick a receiver for a [sounding](testing-on-air.md#sound-the-path-alone). Many receivers on the public lists do not answer, are full, or refuse recordings, so one that worked last week is a better bet than one picked from the map.

These belong to the people who run them and are shared as a courtesy. Connect shortly before you need one, record, and leave.

| Where | Address | From San Francisco Bay, about | Filter as recorded | Tuning error | Notes |
|---|---|---|---|---|---|
| Ukiah, California | `http://22049.proxy.kiwisdr.com:8073` | 220 km | as asked | 0.00 Hz | |
| Washoe Valley, Nevada | `http://96.38.139.10:8073` | 300 km | as asked | 5.5 Hz high | Not locked to GPS, by the look of it. Well inside what the modem allows for. |
| Mojave Desert, California | `http://21214.proxy.kiwisdr.com:8073` | 430 km | as asked | 0.05 Hz low | |
| Crooked River Ranch, Oregon | `http://kk6pr.ddns.net:8077` | 790 km | as asked | 0.08 Hz low | |
| Tempe, Arizona | `http://22738.proxy.kiwisdr.com:8073` | 1,020 km | as asked | 0.00 Hz | |
| Lake Chelan, Washington | `http://k7abj.proxy.kiwisdr.com:8073` | 1,180 km | as asked | 0.75 Hz low | |
| Western Montana (W0AY) | `http://22033.proxy.kiwisdr.com:8073` | 1,220 km | as asked | 0.15 Hz high | |
| Shrewsbury, Vermont (K1VL) | `http://sdr.k1vl.com:8077` | 4,160 km | as asked | 0.02 Hz | Session time is limited. Several receivers at this site. |

All of these were checked on 2026-12-25 (UTC) with `tools/sound-listen --survey 4999`, which asks for a filter of 300 to 2,700 Hz; "as asked" means the recording showed that filter. They write 16-bit, single-channel WAV files at about 12,000 samples a second (the file says 11,998 or 11,999), which `--sound-read` and `--replay` take as they are. Automatic gain control was on.

## From a browser only

These close the connection on `tools/sound-listen`, most likely because their owners do not admit automatic clients. They can still be used by hand: tune in a browser, record with the receiver's own button, and read the file with `--sound-read`.

| Where | Address | Notes |
|---|---|---|
| Grande Prairie, Alberta (VA6MPJ) | `http://172.219.42.8:8073` | Asks for a call sign, then records well. Recorded by hand: filter about 200 to 3,000 Hz whatever is typed after the frequency, tuning 0.44 Hz low. |
| Oakland, California (KN6TYF) | `http://bayarea.proxy.kiwisdr.com:8073` | Not tried by hand. |
| Northern California (KR6LA) | `http://kr6la.proxy.kiwisdr.com:8073` | Not tried by hand. |
| Northern Utah, no. 2 | `http://kiwisdr2.sdrutah.org:8074` | Not tried by hand. |

## What to write down for a new one

- Where it is and its address.
- The date, and the name of the file it wrote: KiwiSDR names carry the receiver, the time, the frequency and the mode.
- The filter the green marker showed, and whether you changed it.
- Anything that got in the way: a full receiver, a time limit, a recording that would not save.

To measure a receiver's tuning and filter, record a minute of WWV with the dial 1 kHz below the carrier (4999, 9999 or 14999 kHz, upper sideband) and send the file with your notes to **test.hf.ratchet@proton.me**, or add a row here.
