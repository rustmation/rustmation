ALTER TABLE flow_package_releases ADD COLUMN removed boolean NOT NULL DEFAULT false;

CREATE FUNCTION rustmation_package_pin_lock_key(p_tenant uuid, p_package text, p_version text)
RETURNS bigint LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT hashtextextended('rustmation.package.pin:' || p_tenant::text || ':' || p_package || '@' || p_version, 0)
$$;

-- A saved graph or run must commit its pin before removal can check for it.
-- Leave missing packages usable in draft graphs; reject pins to a reserved,
-- removed release until its exact artifact is installed again.
CREATE FUNCTION rustmation_guard_package_pins() RETURNS trigger
LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
DECLARE
    pins jsonb;
    pin record;
BEGIN
    pins := jsonb_path_query_array(NEW.definition, '$.nodes[*] ? (@.type == "core.callPackageEntry").config.target.release');
    IF pins = '[]'::jsonb THEN
        RETURN NEW;
    END IF;

    FOR pin IN
        SELECT DISTINCT release->>'package' AS name, release->>'version' AS version, release->>'digest' AS digest
        FROM jsonb_array_elements(pins) AS release
        WHERE release->>'package' IS NOT NULL AND release->>'version' IS NOT NULL AND release->>'digest' IS NOT NULL
        ORDER BY name, version, digest
    LOOP
        PERFORM pg_advisory_xact_lock_shared(rustmation_package_pin_lock_key(NEW.tenant_id, pin.name, pin.version));
        IF EXISTS (
            SELECT 1 FROM flow_package_releases r WHERE r.tenant_id = NEW.tenant_id AND r.name = pin.name
                AND r.version = pin.version AND r.digest = pin.digest AND NOT r.is_test AND r.removed
        ) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', CONSTRAINT = 'package_release_removed',
                MESSAGE = format('package release %s@%s was deleted; reinstall it or choose another release', pin.name, pin.version);
        END IF;
    END LOOP;
    RETURN NEW;
END
$$;

CREATE TRIGGER flows_guard_package_pins BEFORE INSERT OR UPDATE OF definition ON flows
    FOR EACH ROW EXECUTE FUNCTION rustmation_guard_package_pins();
CREATE TRIGGER flow_versions_guard_package_pins BEFORE INSERT OR UPDATE OF definition ON flow_versions
    FOR EACH ROW EXECUTE FUNCTION rustmation_guard_package_pins();
CREATE TRIGGER runs_guard_package_pins BEFORE INSERT OR UPDATE OF definition ON runs
    FOR EACH ROW EXECUTE FUNCTION rustmation_guard_package_pins();
