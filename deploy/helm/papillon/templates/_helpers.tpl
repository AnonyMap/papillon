{{- define "papillon.image" -}}
{{- $image := .Values.image }}
{{- if and (eq .Values.environment "prod") (not $image.digest) }}{{ fail "prod requires image.digest" }}{{ end }}
{{- $ref := printf "%s:%s" $image.repository $image.tag }}
{{- if $image.digest }}
  {{- if not (regexMatch "^sha256:[a-f0-9]{64}$" $image.digest) }}{{ fail "invalid image.digest" }}{{ end }}
  {{- $ref = printf "%s@%s" $image.repository $image.digest }}
{{- end }}
{{- if and (not $image.digest) (eq $image.tag "latest") }}{{ fail "pin an image version" }}{{ end }}
{{- $ref -}}
{{- end }}

{{- define "papillon.db" -}}
{{- $db := .Values.database -}}
- { name: PAPILLON_DB_HOST, value: {{ $db.host | quote }} }
- { name: PAPILLON_DB_PORT, value: {{ $db.port | quote }} }
- { name: PAPILLON_DB_NAME, value: {{ $db.name | quote }} }
- { name: PAPILLON_DB_USER, value: {{ $db.user | quote }} }
- { name: PAPILLON_DB_POOL, value: {{ $db.pool | quote }} }
- { name: PAPILLON_DB_TLS, value: {{ $db.tls | quote }} }
{{- if or $db.caConfigMap $db.caSecret }}
- { name: PAPILLON_DB_CA_FILE, value: /etc/papillon/db/ca.pem }
{{- end }}
{{- end }}

{{- define "papillon.dbVolumes" -}}
{{- $db := .Values.database -}}
{{- with $db.caSecret }}
- name: db-ca
  secret:
    secretName: {{ . | quote }}
    items: [{ key: ca.crt, path: ca.pem }]
{{- end }}
{{- with $db.caConfigMap }}
- { name: db-ca, configMap: { name: {{ . | quote }} } }
{{- end }}
{{- end }}
