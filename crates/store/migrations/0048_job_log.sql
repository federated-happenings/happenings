-- How many jobs of each kind ran on a day, in the time zone of the instance. Numbers only: what a
-- job found stands with the event, the venue or the artist.
CREATE TABLE job_log (
    day  TEXT NOT NULL,
    kind TEXT NOT NULL,
    n    INTEGER NOT NULL,
    PRIMARY KEY (day, kind)
);
