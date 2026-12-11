-- A cloud computer the user added from their provider account instead of having Codync create it: deleting it only
-- takes it out of Codync, its sandbox stays (routes/cloud-computers.ts).
ALTER TABLE cloud_machines ADD COLUMN imported INTEGER NOT NULL DEFAULT 0;

-- Invites into the owner's codync-network for their cloud computers (routes/network-invites.ts): one of their computers
-- already in a network makes one and seals it to the cloud computer's box key, so this cloud only carries it until the
-- cloud computer says how it went.
CREATE TABLE network_invites (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL,
  computer_id TEXT NOT NULL,
  network TEXT NOT NULL,
  sealed TEXT NOT NULL,
  expires_at INTEGER NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX network_invites_one ON network_invites(computer_id, network);
