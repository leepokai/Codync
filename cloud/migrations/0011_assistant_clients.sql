-- Each cloud assistant app (an OAuth client of the account: ChatGPT, Claude, …) gets one address on the account,
-- the same on every computer (docs/features/cloud-assistants.md#one-address-per-assistant-app). `client_id` is what
-- Clerk names the client (a Client ID Metadata Document's URL); `address` comes from its domain, numbered on a clash;
-- `label` is shown beside the domain. An address once given never goes to another client (`assistant_retired`).
CREATE TABLE assistant_clients (
  owner_user_id TEXT NOT NULL,
  client_id TEXT NOT NULL,
  address TEXT NOT NULL,
  label TEXT NOT NULL,
  domain TEXT,
  created_at INTEGER NOT NULL,
  last_seen_at INTEGER NOT NULL,
  PRIMARY KEY (owner_user_id, client_id),
  UNIQUE (owner_user_id, address)
);

CREATE TABLE assistant_retired (
  owner_user_id TEXT NOT NULL,
  address TEXT NOT NULL,
  PRIMARY KEY (owner_user_id, address)
);
