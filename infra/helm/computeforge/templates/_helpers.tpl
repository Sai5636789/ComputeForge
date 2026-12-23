{{- define "computeforge.labels" -}}
app.kubernetes.io/part-of: computeforge
app.kubernetes.io/managed-by: {{ .Release.Service }}
{{- end -}}
