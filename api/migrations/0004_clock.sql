-- The household's time zone (IANA, "America/Chicago"). With one set, the api
-- keeps the controller's clock right itself (clock.rs), for a controller cut
-- off from Rain Bird's cloud, which otherwise sets it. Null leaves the clock
-- alone.
ALTER TABLE settings ADD COLUMN time_zone TEXT;
