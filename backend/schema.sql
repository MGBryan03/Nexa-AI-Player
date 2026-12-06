-- Proposed SQLite schema, not applied automatically.
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS configuration (key TEXT PRIMARY KEY, value_json TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS agents (id TEXT PRIMARY KEY, name TEXT NOT NULL, strategy TEXT NOT NULL, config_json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS models (id TEXT PRIMARY KEY, name TEXT NOT NULL, version TEXT NOT NULL, format TEXT NOT NULL CHECK(format IN ('onnx','pytorch')), metadata_json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS scenarios (id TEXT PRIMARY KEY, name TEXT NOT NULL, config_json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS sessions (id TEXT PRIMARY KEY, scenario_id TEXT NOT NULL REFERENCES scenarios(id), status TEXT NOT NULL, started_at TEXT, ended_at TEXT);
