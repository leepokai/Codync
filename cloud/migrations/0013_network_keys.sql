-- The public keys a computer has in its codync-networks (JSON array of hex keys), which it sends itself
-- (routes/network-keys.ts): how the account's other computers know which computers of a network are the user's own.
ALTER TABLE computers ADD COLUMN network_keys TEXT NOT NULL DEFAULT '[]';
