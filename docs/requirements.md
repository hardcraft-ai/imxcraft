# Rules of the monitor

Code and tests refer to these numbers. They are our own choices for a demonstration, made after reading about alarm systems in general; they are no
standard, and meeting them proves nothing about safety. Numbers are never used again for another rule.

| | |
|---|---|
| ALM-01, 02 | A crossed limit starts the delay without any signal; a value that comes back in time sets the delay to zero |
| ALM-03 | After the delay: sound, light, message, log |
| ALM-04, 05 | Acknowledging silences only that alarm; its message stays, and the acknowledgement ends with the condition |
| ALM-06 | Medium, low and technical alarms end by themselves |
| ALM-07, 08 | A high alarm that ended unseen stays as text until somebody confirms it |
| ALM-09 | A raised priority sounds again |
| ALM-10, 11 | Audio pause: 120 s, everything stays visible; it ends by time, by the user or with a new high alarm |
| ALM-12 | A value that vanishes never ends an alarm quietly |
| ALM-20, 31 | Limits, delays and priorities are data with a written reason, not code |
| ALM-24, 25 | High flashes at 2 Hz, medium at 0.5 Hz, low is steady; light and sound follow the highest priority, equal messages take turns every 2 s |
| ALM-27 | A broken sensor link is an alarm of its own |
| ALM-32 | At most 500 ms of our own from condition to sound |
| ALM-33, 34 | A reminder every 2 min for an unseen alarm; unseen alarms survive a restart |
| DAT-01, 02 | Every value carries its validity; a doubtful one has `?`, a missing one is `-?-` |
| DAT-03, 04, 05 | Stale after 3 s, with its age; gone after 10 s, with an alarm; age is counted on a monotonic clock |
| DAT-07 | A gap in a trace is drawn as a gap |
| MOD-04 | The source (simulated, recorded, live) is told by the source, never by a user interface |
| MOD-05, 06 | A nomenclature code only when confirmed; units as UCUM codes |
| HAL-21 | A sensor held against the hub is offered for pairing; nothing is paired before the person says yes, and a sensor whose label no hub has read is not offered |
| HAL-20 | A sensor in use is handed over to another hub that is shown its label: the first lets it go only to a hub that proves it has the key, no alarm comes of it, and the stored measurements go on without a gap |
| HAL-01, 03 | A sensor adapter is a separate program behind one interface; an unknown protocol version is refused visibly |
| HAL-06 | Touch is read straight from the kernel |
| HAL-08 | The simulator gives the same data for the same seed |
| HAL-22 | Without a sensor nothing is measured, simulated or alarmed, and the screen says so; it goes dark in 20 s |
| HAL-11 | A screen that does not answer for 2 s is an alarm |
| UI-02, 04 | Nothing covers banner, status, alarms, values or buttons; a value without unit, validity and age cannot be shown |
| COL-08 | Filled red, yellow and cyan belong to alarms only |
| AI-03 | An agent's proposal needs a touch on the device; it expires in 60 s |
| AI-04 | Scenarios only when the data is simulated |
| AI-05 | An agent never silences, pauses or acknowledges an alarm, or changes a limit |
| AI-10 | The agent's server is a process and user of its own |
| AI-13, 14 | An agent's text has its own panel over the trace, always labelled as made by an AI |
| AI-17, 18, 19 | A switch turns agents off; asked to silence, an agent refuses and points at the button; texts from outside are data |
| LOG-06 | Every request of an agent is in the log |
| CHK-06, 11, 13 | Tests: alarm colours only in the alarm area; no unlisted tool; the banner in every picture |
