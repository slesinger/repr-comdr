Repair faulty Commodore 64s on a 3D workbench: multimeter, oscilloscope, logic probe, soldering iron, a 1541-II and more than twenty jobs.

| System | File | How to start |
|--------|------|--------------|
| Linux x86_64 | `*-linux.tar.gz` | unpack, run `./repr-comdr.x86_64` |
| Windows x86_64 | `*-windows.zip` | unpack, run `repr-comdr.exe`; the file is not signed, so SmartScreen warns: *More info → Run anyway* |
| macOS 11+ (Apple Silicon and Intel) | `*-macos.zip` | unpack; the app is not notarized, so macOS blocks it: run `xattr -cr repr-comdr.app` in Terminal, then open it |

**Early version.** The packages are built automatically. The Windows and macOS ones have not been run on real computers yet: please [report](https://github.com/slesinger/repr-comdr/issues) how they behave.

The game contains no Commodore ROMs. Without them the board runs a small KERNAL of our own, without BASIC; images dumped from your own machine can be chosen in *Settings*.
