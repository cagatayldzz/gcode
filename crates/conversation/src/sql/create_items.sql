CREATE TABLE IF NOT EXISTS items (
  conversation TEXT NOT NULL,
  position INTEGER NOT NULL,
  body TEXT NOT NULL,
  PRIMARY KEY (conversation, position)
)
