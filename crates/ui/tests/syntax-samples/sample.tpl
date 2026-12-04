{{- define "service.labels" -}}
app.kubernetes.io/name: {{ .Chart.Name | quote }}
{{- if .Values.feature.enabled }}
feature: {{ default "stable" .Values.feature.channel | quote }}
{{- end }}
{{- end }}
