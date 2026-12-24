#!/usr/bin/env bash
# Start the isolated integration TAK Server without racing its config profile.
set -eo pipefail

cd /opt/tak
. ./setenv.sh
set -u

# TAK Server creates this local default during config startup. Its stock
# container script launches all profiles concurrently, so they can race here.
rm -f /opt/tak/TAKIgniteConfig.xml
: > /opt/tak/logs/takserver-config.log

server_log=/opt/tak/logs/takserver.log
java -jar -Xmx"${CONFIG_MAX_HEAP}"m -Dspring.profiles.active=config takserver.war >>"$server_log" 2>&1 &
config_pid=$!
config_ready=false
for ((elapsed = 0; elapsed < 120; elapsed++)); do
    if [[ -s /opt/tak/TAKIgniteConfig.xml ]]; then
        initial_size=$(stat -c '%s' /opt/tak/TAKIgniteConfig.xml)
        sleep 2
        if [[ "$initial_size" == "$(stat -c '%s' /opt/tak/TAKIgniteConfig.xml)" ]]; then
            config_ready=true
            break
        fi
    fi
    if ! kill -0 "$config_pid" 2>/dev/null; then
        echo '[felrax-tak-integration] TAK config profile exited before creating its config file' >&2
        exit 1
    fi
    sleep 1
done
if [[ "$config_ready" != true ]]; then
    echo '[felrax-tak-integration] TAK config profile did not create its config file within 2 minutes' >&2
    exit 1
fi

# The config process joins Ignite once messaging starts. Waiting for its
# initial file avoids the copy race, then starting messaging gives config its
# cluster before the API service needs it.
java -jar -Xmx"${MESSAGING_MAX_HEAP}"m -Dspring.profiles.active=messaging takserver.war >>"$server_log" 2>&1 &
java -jar -Xmx"${API_MAX_HEAP}"m -Dspring.profiles.active=api -Dkeystore.pkcs12.legacy takserver.war >>"$server_log" 2>&1 &
java -jar -Xmx"${RETENTION_MAX_HEAP}"m takserver-retention.jar >>"$server_log" 2>&1 &
java -jar -Xmx"${PLUGIN_MANAGER_MAX_HEAP}"m -Dloader.path=WEB-INF/lib-provided,WEB-INF/lib,WEB-INF/classes,file:lib/ takserver-pm.jar >>"$server_log" 2>&1 &

(
    for ((elapsed = 0; elapsed < 1200; elapsed += 5)); do
        if grep -Fq 'NioServer - Server started' /opt/tak/logs/takserver-messaging.log 2>/dev/null; then
            cd /opt/tak
            for ((attempt = 0; attempt < 60; attempt++)); do
                if timeout 120 java -jar utils/UserManager.jar certmod -A certs/files/admin.pem; then
                    echo '[felrax-tak-integration] admin certificate authorized'
                    exit 0
                fi
                sleep 5
            done
            echo '[felrax-tak-integration] could not authorize the lab admin certificate' >&2
            exit 1
        fi
        sleep 5
    done
    echo '[felrax-tak-integration] TAK messaging listener did not become ready within 20 minutes' >&2
    exit 1
) >>"$server_log" 2>&1 &

wait
