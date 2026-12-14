### Replay: local listening stats.

replay-title = Replay
replay-listened-for = Listening time
replay-period-week = Last 7 days
replay-period-month = Last 30 days
replay-period-year = This year
replay-period-all = All time
replay-plays = Plays
replay-songs = Songs
replay-artists = Artists
replay-top-songs = Top songs
replay-top-artists = Top artists
replay-empty-title = No listening history yet
replay-empty = Stats appear here once you start playing music.
replay-top-artist = Top artist
replay-share = { $percent }% of your listening
replay-unit-d = d
replay-unit-h = h
replay-unit-min = min
replay-plays-count =
    { $count ->
        [one] { $count } play
       *[other] { $count } plays
    }
replay-minutes = { $minutes } min
replay-hours-minutes = { $hours } h { $minutes } min
replay-days-hours = { $days } d { $hours } h
replay-clear = Clear history
replay-clear-desc = Delete every recorded listen. This can't be undone.
replay-clear-confirm = Delete history
replay-clear-cancel = Cancel

# Tabs and sections
replay-tab-overview = Overview
replay-tab-artists = Artists
replay-tab-songs = Songs
replay-tab-albums = Albums
replay-tab-taste = Taste
replay-top-albums = Top albums
replay-albums-none = Albums appear here as you play songs from them.
replay-sec-rhythm = Listening patterns
replay-sec-highlights = Highlights
replay-light = Stats get more detailed as your history grows.
replay-song-share = { $title } is { $percent }% of your plays

# Comparison
replay-before-week = the week before
replay-before-month = the 30 days before
replay-before-year = last year
replay-vs-up = Up { $percent }% on { $before }
replay-vs-down = Down { $percent }% on { $before }

# Dates
replay-date = { $month } { $day }
replay-mo-1 = Jan
replay-mo-2 = Feb
replay-mo-3 = Mar
replay-mo-4 = Apr
replay-mo-5 = May
replay-mo-6 = Jun
replay-mo-7 = Jul
replay-mo-8 = Aug
replay-mo-9 = Sep
replay-mo-10 = Oct
replay-mo-11 = Nov
replay-mo-12 = Dec
replay-wd-mon = Mon
replay-wd-tue = Tue
replay-wd-wed = Wed
replay-wd-thu = Thu
replay-wd-fri = Fri
replay-wd-sat = Sat
replay-wd-sun = Sun

# Charts
replay-chart-days = Daily listening
replay-chart-weeks = Weekly listening
replay-chart-donut = Share by artist
replay-chart-clock = Listening by hour
replay-chart-heat = Listening by day and hour
replay-clock-peak = peak hour
replay-others = Other artists
replay-unit-days =
    { $count ->
        [one] day
       *[other] days
    }
replay-streak-now = Current streak
replay-streak-best = Longest streak
replay-streak-active = Active days
replay-streak-ended = Ended { $date }
replay-streak-of =
    { $days ->
        [one] of 1 day
       *[other] of { $days } days
    }

# Highlights
replay-fact-new = New artists
replay-fact-new-artists =
    { $count ->
        [one] One new artist
       *[other] { $count } new artists
    }
replay-fact-new-sub = Artists you hadn't played before
replay-fact-binge = Most listened day
replay-fact-song = Top song
replay-fact-song-first = First played { $date }
replay-fact-song-click = First played { $date }, most played from { $clicked }

# Personality
replay-arch-label = Listening style
replay-arch-loyalist = Loyalist
replay-arch-loyalist-line = Most of your listening goes to a few artists.
replay-arch-diver = Deep Diver
replay-arch-diver-line = You replay the same songs often.
replay-arch-explorer = Explorer
replay-arch-explorer-line = You listen to a wide range of artists.
replay-arch-owl = Night Owl
replay-arch-owl-line = Most of your listening happens at night.
replay-arch-bird = Early Bird
replay-arch-bird-line = Most of your listening happens in the morning.
replay-arch-regular = Regular
replay-arch-regular-line = Your listening is spread evenly through the day.
replay-part-morning = Morning
replay-part-afternoon = Afternoon
replay-part-evening = Evening
replay-part-night = Night

# Taste
replay-card-discovery = Discovery
replay-disc-line = of the artists you played were new to you
replay-disc-line-recent = of the artists you played in the last 30 days were new to you
replay-disc-detail = { $artists } new artists, { $songs } new songs
replay-disc-none = Not enough history to compare yet.
replay-card-variety = Variety
replay-variety-of = out of 100
replay-variety-explain = How evenly your time spreads over artists: 0 is one artist on repeat, 100 is every artist equally.
replay-variety-like = Like listening to { $count } artists equally
replay-variety-none = Play more artists to see a variety score.
replay-card-time = Time of day
replay-card-session = Longest session
replay-session-sub =
    { $songs ->
        [one] One song
       *[other] { $songs } songs
    } in a row, starting { $date } at { $time }
replay-session-none = Your longest listening session appears here.
replay-card-loyalty = Loyalty
replay-weeks-of = { $weeks } of { $total } weeks
replay-loyalty-none = Artists you play week after week appear here.
replay-card-obsessions = On repeat
replay-burst-sub = { $plays } plays in 3 days, { $artist }, from { $date }
replay-obsessions-none = Songs you play many times within a few days appear here.
replay-card-change = What's changed
replay-change-ago = A month ago
replay-change-ago-text = Mostly { $artist }
replay-change-rising = Rising
replay-change-fading = Fading
replay-change-none = No significant changes recently.
replay-card-firsts = First listens
replay-first-ever = First listen
replay-first-period = First in this period
replay-first-sub = { $artist }, { $date }
replay-firsts-none = Your first listens appear here.
