-- Schedules own their runs. A schedule (a row of `profiles`) is a named set
-- of runs (rows of `programs`), and each run belongs to exactly one
-- schedule. One schedule is in use: its runs water (`enabled`), the others'
-- do not. Until now a program could sit in several saved schedules at once,
-- so editing it changed all of them; db.rs (`own_programs`) gives each one a
-- single schedule, copying those that were shared, once the programs have
-- been read from the controller.

ALTER TABLE programs ADD COLUMN profile_id INTEGER REFERENCES profiles (id);

-- Run names are unique within their schedule, not across all of them:
-- "Morning" can be in Stage 1 and Stage 2.
DROP INDEX programs_name;
CREATE UNIQUE INDEX programs_name ON programs (profile_id, name COLLATE NOCASE);

-- The schedule in use. One row.
CREATE TABLE in_use (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    profile_id INTEGER REFERENCES profiles (id) ON DELETE SET NULL
);
INSERT INTO in_use (id) VALUES (1);

-- The water restriction rule a schedule is for ("stage-1", "stage-3-winter",
-- restrictions.rs RULES): when the utility's stage calls for that rule, the
-- schedule goes in use. At most one schedule per rule. Until now the link
-- was the schedule's name, so renaming it broke the link: start from the
-- names.
ALTER TABLE profiles ADD COLUMN rule TEXT;
UPDATE profiles SET rule = 'stage-3-winter' WHERE lower(trim(name)) = 'stage 3 winter';
UPDATE profiles SET rule = 'stage-' || substr(trim(name), 7)
WHERE lower(trim(name)) IN ('stage 1', 'stage 2', 'stage 3', 'stage 4');
CREATE UNIQUE INDEX profiles_rule ON profiles (rule) WHERE rule IS NOT NULL;

-- The rule last applied, so a renamed schedule is not applied again.
ALTER TABLE restriction_applied ADD COLUMN rule TEXT;
