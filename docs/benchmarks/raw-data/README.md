# Raw Benchmark Data

`boot13_to_boot19.csv` contains the session samples supplied for Boot #13 through Boot #19. The `runs` column is set to `1` because each row represents one recorded sample, not an aggregate of repeated runs.

The exact source commit for Boot #19 was not present in the supplied records, so its `commit_ref` is `not_recorded`. Do not replace that value with the repository HEAD at documentation-generation time: the current HEAD is not proof of the commit that produced an earlier benchmark.

`repository_environment_snapshot.json` records the repository revision and selected environment variables visible to the PowerShell process when this documentation script ran. It is a snapshot of the current shell, not a reconstruction of the historical configuration used by Boot #13 through Boot #19.