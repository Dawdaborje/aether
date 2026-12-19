-- What a plugin offers and asks when somebody starts something new (`[setup]` in its manifest), its files read in.
DEFINE FIELD IF NOT EXISTS setup ON TABLE plugins TYPE option<object>;
