# Rusterino and Chatterino memory test

## Three live chats

On December 28, 2026, we sampled two already-running, signed-in Windows 11 sessions for three minutes. We saw the same three live Twitch channels in both apps. Chatterino also had three offline tabs. Different channels were in the foreground. Rusterino had been open for about 49 minutes and Chatterino for 16 minutes when sampling started. These are process ages, not time spent watching the three streams. Window sizes, zoom, caches and settings were not standardized.

| Client | Processes measured | Median private working set | Peak private working set | Median main-process working set | Peak main-process working set |
| --- | ---: | ---: | ---: | ---: | ---: |
| Rusterino 0.2.20 | 1 | 20.7 MiB | 22.0 MiB | 53.0 MiB | 54.2 MiB |
| Chatterino 2.5.6 | 1 | 555.5 MiB | 582.1 MiB | 615.8 MiB | 642.4 MiB |

The first two measurements count physical memory private to each process. The chart and table compare one main process per app. Exclude Crashpad rows when reproducing them. For comparison with grouped Task Manager readings, including the crash handler raised Chatterino’s median to 556.5 MiB and its peak to 583.2 MiB. The last two measurements use the main process's [full working set](https://learn.microsoft.com/en-us/windows/win32/memory/working-set), including shared pages, as in our earlier tests. Never add these two metrics together. Private working set is different from private committed bytes. A Task Manager screenshot captures a single moment and can differ from the median.

We used the Windows performance counters WorkingSetPrivate and WorkingSet in Win32_PerfRawData_PerfProc_Process. For each series we converted bytes to MiB (1,048,576 bytes), averaged the two middle values of the 180 sorted samples for the median and took the largest observed sample for the peak. The sampler checked parent process IDs and creation times at the beginning and end. The CSV contains the elapsed time and three rows per sample. These observations cannot predict memory savings in a matched test.

To repeat, open both clients, verify the channels and account status, and run [sample-live.ps1](site/benchmarks/sample-live.ps1) in PowerShell 7. Enter the two main process IDs from Task Manager when prompted. The script expects exactly one Chatterino crash handler and no other direct children. It leaves the windows open. [Download all 540 rows](site/benchmarks/live-sessions.csv).

## Fresh guest profiles

We measured two portable Windows chat clients using the same live Twitch channels at the same time. Each row summarizes 90 main-process samples from one run. Values are in MiB (1,048,576 bytes).

| Twitch tabs | App | Median working set | Max working set | Median private bytes |
| ---: | --- | ---: | ---: | ---: |
| 1 | Rusterino | 36.1 | 37.0 | 15.8 |
| 1 | Chatterino | 126.7 | 131.6 | 82.5 |
| 3 | Rusterino | 38.3 | 41.2 | 18.2 |
| 3 | Chatterino | 153.7 | 159.3 | 109.5 |

### Test conditions

- Windows 11 Pro x64, build 26300, 32 GiB installed memory. PowerShell 7.7.0. December 28, 2026.
- [Rusterino v0.2.22](https://github.com/FahadArfin/Rusterino/releases/tag/v0.2.22) and [Chatterino v2.5.6 Portable](https://github.com/Chatterino/chatterino2/releases/tag/v2.5.6). We checked Rusterino's GitHub attestation and Chatterino's published ZIP checksum. Both were unmodified release binaries.
- One channel used xqc. Three channels used xqc, caseoh_ and summit1g, with xqc selected. We started each pair with fresh guest profiles, default emote settings and nominal 740 × 800 windows. The windows could overlap. No messages were sent. Existing personal sessions were excluded from the samples.
- After starting both processes, we waited 30 seconds. We then sampled each process at seconds 31 through 120. The median averages the two middle samples. The maximum is the largest sample, so it can miss spikes between samples. Percentage differences use the unrounded medians and Chatterino as the denominator.
- **Working set** is resident physical memory, including shared pages. **Private bytes** measure private committed memory, which can include nonresident pages. Do not add the two counters. Neither measures total system impact, helper processes or GPU allocations.
- We discarded preliminary attempts interrupted by a window-position prompt or missing window. The script checks the window title and handle for every sample. It does not measure message delivery or guarantee identical traffic. Profiles, caching, channel activity and the clients' different feature sets affect the results. Longer sessions and signed-in use remain untested here.

### Reproduce the guest test

Download the versions above and [measure.ps1](site/benchmarks/measure.ps1) to the same folder. Verify the downloads first. Use PowerShell 7.4 or later on Windows. Leave both test windows open and avoid interacting with them during each run.

```powershell
./measure.ps1 -Rusterino (Resolve-Path ./Rusterino.exe) -ChatterinoZip (Resolve-Path ./Chatterino.Portable.zip) -Output ./new-run.csv
```

The script closes only the processes it started. Its disposable profiles remain in a new `chat-bench-*` directory under the Windows temporary folder. Compare your file with the [original 360 samples](site/benchmarks/memory.csv). Live traffic changes over time.

## Four-tab comparison

We also measured four processes concurrently on the same PC with the same app versions. Each had the same four Twitch tabs with the same busy live stream selected. Values are in MiB.

| Profile | App | Median working set | Max working set | Median private bytes |
| --- | --- | ---: | ---: | ---: |
| Signed in | Rusterino | 41.2 | 43.1 | 20.9 |
| Signed in | Chatterino | 327.6 | 389.5 | 275.1 |
| Guest | Rusterino | 41.5 | 42.7 | 21.8 |
| Guest | Chatterino | 161.9 | 190.3 | 118.4 |

**Read this as a snapshot of real use.** The signed-in Chatterino window was already receiving chat when the other three clients launched. Its process was about 182 seconds older. The installed and portable Chatterino executables had identical SHA-256 hashes. Rusterino used the same release binary for both profiles. The guest profiles were fresh. Signed-in clients used existing settings. Window dimensions targeted 523 × 1280, with differences in window decoration and visible rows. We did not reset prior history or caches.

We excluded a separate new Chatterino launch that displayed a username but failed authentication. For this comparison we checked the account indicators and live chat in the working windows. No chat was sent. We collected the same two counters as above from seconds 31 through 210 of the sampling clock. Each median uses all 180 samples for that process. Helper processes are excluded. Different uptimes, existing profiles and channel activity prevent attributing the full difference to login.

### Repeat the four-tab comparison

Start signed-in and guest instances of both clients. Use the same four channels and selected tab throughout. Verify that messages are arriving in all four windows. Use separate portable profiles for guests. To reduce the age difference in a new test, start the four processes together.

Use Task Manager to identify each process ID. Run [sample-four.ps1](site/benchmarks/sample-four.ps1) in PowerShell and supply those IDs when prompted. This standalone sampler mirrors the timing and counters of the original test harness and leaves the windows open. Compare against the [720 original samples](site/benchmarks/four-tabs.csv). Rows with the Guest suffix are guest processes. The published data excludes account details, channel lists and message content.

[Back to Rusterino](README.md)
