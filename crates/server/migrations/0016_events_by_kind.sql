-- Most of a device's events are heartbeats, so reading one kind of event (its presents, saves or starts) over a stretch
-- walked every other event too.
CREATE INDEX events_device_kind_ts ON events (device_id, kind, ts);
