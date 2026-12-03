CREATE TABLE BluefinDeviceLinkState (
    Id INTEGER PRIMARY KEY CHECK (Id = 1),
    Endpoint BLOB NOT NULL CHECK (length(Endpoint) = 32),
    Revision INTEGER NOT NULL CHECK (Revision >= 0),
    Peers TEXT NOT NULL CHECK (length(Peers) <= 262144)
);
