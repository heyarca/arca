-- Apply after 0009. Existing rows receive no runner privilege until individually provisioned.
ALTER TABLE devices ADD COLUMN max_claim_epoch uuid NOT NULL DEFAULT gen_random_uuid();

CREATE FUNCTION max_rotate_device_claim_epoch() RETURNS trigger AS $$
BEGIN
  NEW.max_claim_epoch = gen_random_uuid();
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- All account-claim writers, including older deployed versions, rotate the claim.
CREATE TRIGGER max_device_claim_epoch BEFORE UPDATE OF user_id, organization_id, claimed_at ON devices
  FOR EACH ROW EXECUTE FUNCTION max_rotate_device_claim_epoch();

ALTER TABLE max_runners
  ADD COLUMN credential_hash text CONSTRAINT max_runners_credential_hash_check CHECK (credential_hash ~ '^[a-f0-9]{64}$'),
  ADD COLUMN credential_generation uuid NOT NULL DEFAULT gen_random_uuid();

CREATE FUNCTION max_runner_rotate_generation() RETURNS trigger AS $$
BEGIN
  NEW.credential_generation = gen_random_uuid();
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER max_runner_credential_rotation BEFORE UPDATE OF credential_hash ON max_runners
  FOR EACH ROW EXECUTE FUNCTION max_runner_rotate_generation();
