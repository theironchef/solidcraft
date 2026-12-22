# Fork build

Builds and tests any ref of this fork on GitHub's standard runners. Not for merging: this branch shares no history with main.

    python3 -I start.py REF PRESET [PRESET...]
    git commit -am "What is being tested" && git push

Each push starts one run with one machine per preset. Presets are listed in `start.py`.
Each job's artifact holds the logs, the time and peak memory (`summary.txt`) and any results.
