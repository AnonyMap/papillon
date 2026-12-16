# Generate a one-shot Job from a suspended backup CronJob. No shell interpolation.
if .kind != "CronJob" or .spec.suspend != true or ((.status.active // []) | length) != 0 then
  error("Suspend backups and wait for active Jobs to finish first")
elif ($archive | test("^papillon-[A-Za-z0-9.-]+\\.tar$") | not) then
  error("Expected a Papillon archive filename")
else
  {apiVersion:"batch/v1", kind:"Job",
   metadata:{name:(.metadata.name | sub("-backup$"; "-restore")), namespace:.metadata.namespace},
   spec:.spec.jobTemplate.spec}
  | .spec.template.spec.containers |= map(
      if .name == "backup" then
        .command = ["papillon"] | .args = ["restore", ("/backups/" + $archive), "--yes"]
        | (.volumeMounts[] | select(.name == "archives")).readOnly = true
      else . end)
end
