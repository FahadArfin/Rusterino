# Rusterino and Chatterino memory test

We measured two portable Windows chat clients using the same live Twitch channels at the same time. Each row summarizes 90 main-process samples from one run. Values are in MiB (1,048,576 bytes).

| Twitch tabs | App | Median working set | Max working set | Median private bytes |
| ---: | --- | ---: | ---: | ---: |
| 1 | Rusterino | 36.1 | 37.0 | 15.8 |
| 1 | Chatterino | 126.7 | 131.6 | 82.5 |
| 3 | Rusterino | 38.3 | 41.2 | 18.2 |
| 3 | Chatterino | 153.7 | 159.3 | 109.5 |

## Test conditions

- Windows 11 Pro x64, build 26300, 32 GiB installed memory. PowerShell 7.7.0. December 28, 2026.
- [Rusterino v0.2.22](https://github.com/FahadArfin/Rusterino/releases/tag/v0.2.22) and [Chatterino v2.5.6 Portable](https://github.com/Chatterino/chatterino2/releases/tag/v2.5.6). We checked Rusterino's GitHub attestation and Chatterino's published ZIP checksum. Both were unmodified release binaries.
- One channel used xqc. Three channels used xqc, caseoh_ and summit1g, with xqc selected. We started each pair with fresh guest profiles, default emote settings and nominal 740 × 800 windows. The windows could overlap. No messages were sent. Existing personal sessions were excluded from the samples.
- After starting both processes, we waited 30 seconds. We then sampled each process at seconds 31 through 120. The median averages the two middle samples. The maximum is the largest sample, so it can miss spikes between samples. Percentage differences use the unrounded medians and Chatterino as the denominator.
- **Working set** is resident physical memory, including shared pages. **Private bytes** measure private committed memory, which can include nonresident pages. Do not add the two counters. Neither measures total system impact, helper processes or GPU allocations.
- We discarded preliminary attempts interrupted by a window-position prompt or missing window. The script checks the window title and handle for every sample. It does not measure message delivery or guarantee identical traffic. Profiles, caching, channel activity and the clients' different feature sets affect the results. Longer sessions and signed-in use remain untested here.

## Reproduce

Download the versions above and [measure.ps1](site/benchmarks/measure.ps1) to the same folder. Verify the downloads first. Use PowerShell 7.4 or later on Windows. Leave both test windows open and avoid interacting with them during each run.

```powershell
./measure.ps1 -Rusterino (Resolve-Path ./Rusterino.exe) -ChatterinoZip (Resolve-Path ./Chatterino.Portable.zip) -Output ./new-run.csv
```

The script closes only the processes it started. Its disposable profiles remain in a new `chat-bench-*` directory under the Windows temporary folder. Compare your file with the [original 360 samples](site/benchmarks/memory.csv). Live traffic changes over time.

[Back to Rusterino](README.md)
