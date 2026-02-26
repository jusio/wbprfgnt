CREATE TABLE proofs (
    difficulty  INTEGER      NOT NULL,
    token       TEXT         NOT NULL CHECK (char_length(token) <= 1000),
    nonce       BIGINT[]     NOT NULL,
    created_at  TIMESTAMPTZ  NOT NULL DEFAULT now(),
    PRIMARY KEY (difficulty, token)
);
