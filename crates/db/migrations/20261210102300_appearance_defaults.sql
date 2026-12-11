CREATE TABLE appearance_defaults (
    singleton BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (singleton),
    light_scheme INTEGER NOT NULL,
    dark_scheme INTEGER NOT NULL
);
