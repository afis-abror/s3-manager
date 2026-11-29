#!/usr/bin/env bash
# Write ~/.kube/config for the deploy jobs from three repository secrets:
#
#   KUBE_SERVER   API server URL, e.g. https://<host>:<port>
#   KUBE_CA_DATA  base64 CA bundle of that API server
#   KUBE_TOKEN    token of the namespaced ci-deployer service account
#
# The repository is public, so its logs are too. GitHub hides a secret only
# where its exact value appears, and kubectl errors print the host or
# host:port without the scheme, so those forms are masked as well.
set -euo pipefail

missing=()
for name in KUBE_SERVER KUBE_CA_DATA KUBE_TOKEN; do
  [[ -n "${!name:-}" ]] || missing+=("$name")
done
if ((${#missing[@]})); then
  echo "::error::repository secrets not set: ${missing[*]}"
  exit 1
fi

authority="${KUBE_SERVER#*://}"
authority="${authority%%/*}"
echo "::add-mask::${authority}"
echo "::add-mask::${authority%%:*}"

mkdir -p ~/.kube
umask 077
cat >~/.kube/config <<EOF
apiVersion: v1
kind: Config
clusters:
  - name: cluster
    cluster:
      server: ${KUBE_SERVER}
      certificate-authority-data: ${KUBE_CA_DATA}
users:
  - name: ci-deployer
    user:
      token: ${KUBE_TOKEN}
contexts:
  - name: deploy
    context:
      cluster: cluster
      user: ci-deployer
      namespace: s3-manager
current-context: deploy
EOF
