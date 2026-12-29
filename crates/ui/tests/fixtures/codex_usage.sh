#!/bin/sh
# Stands in for Codex's app server asked for its rate limits: 21% of the 5-hour limit and 3% of the weekly one are used.
echo '{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":21},"secondary":{"usedPercent":3}}}}'
cat >/dev/null
