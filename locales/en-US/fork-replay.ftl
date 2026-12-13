### Replay: local listening stats.

replay-title = Replay
replay-intro = Your listening, kept on this computer only.
replay-period-week = Last 7 days
replay-period-month = Last 30 days
replay-period-year = This year
replay-period-all = All time
replay-listening-time = Listening time
replay-plays = Plays
replay-songs = Songs
replay-artists = Artists
replay-top-songs = Top songs
replay-top-artists = Top artists
replay-empty = Nothing here yet. Songs you listen to for at least 10 seconds show up here.
replay-loading = Loading…
replay-plays-count =
    { $count ->
        [one] { $count } play
       *[other] { $count } plays
    }
replay-minutes = { $minutes } min
replay-hours-minutes = { $hours } h { $minutes } min
replay-days-hours = { $days } d { $hours } h
replay-pause = Keep a listening history
replay-pause-desc = Turn off to stop recording what you play. What is already recorded stays.
replay-clear = Clear history
replay-clear-desc = Delete every recorded listen. This can't be undone.
replay-clear-confirm = Delete history
replay-clear-cancel = Cancel
