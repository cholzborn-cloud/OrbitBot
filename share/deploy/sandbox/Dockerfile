FROM node:24-bookworm-slim
LABEL orbitbot.image=sandbox

ENV DEBIAN_FRONTEND=noninteractive
# A line that drops for a moment must not end the build: every download tries again and has a limit. `apt-get
# update` only warns about a list it could not load, and the next install then fails for another reason.
RUN printf '%s\n' 'APT::Update::Error-Mode "any";' 'Acquire::Retries "5";' \
       'Acquire::http::Timeout "30";' 'Acquire::https::Timeout "30";' > /etc/apt/apt.conf.d/80orbitbot-downloads \
    && apt-get update \
    && apt-get install -y --no-install-recommends bash ca-certificates curl git util-linux \
       xvfb openbox x11vnc xdotool imagemagick socat python3-pytest \
       xfce4 xfce4-terminal dbus-x11 adwaita-icon-theme fonts-dejavu-core \
    && rm -rf /var/lib/apt/lists/* \
    && install -D -m 0644 /etc/xdg/xfce4/panel/default.xml \
       /etc/xdg/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml

# Pinned (P0-3): the login fill needs `agent-browser batch --json` on stdin; 0.45.0 documents batch.
# Chrome for Testing has no Linux arm64 build, so arm64 (Apple-chip Macs, arm servers) uses
# Debian's Chromium; x86-64 keeps the Chrome build agent-browser was tested with.
# npm waits this long (ms) on a line without data. "::share" lines are the part of a step that is done; install-server.sh moves the bar with them.
RUN timeout 1800 npm install --global --fetch-retries=5 --fetch-timeout=60000 agent-browser@0.45.0 \
    && if [ "$(dpkg --print-architecture)" = arm64 ]; then \
         apt-get update \
         && apt-get install -y --no-install-recommends chromium \
         && rm -rf /var/lib/apt/lists/* \
         && ln -s /usr/bin/chromium /usr/local/bin/orbitbot-chrome; \
       else \
         { timeout 3600 agent-browser install --with-deps \
           || { sleep 15; timeout 3600 agent-browser install --with-deps; }; } \
         && chrome=$(echo /root/.agent-browser/browsers/chrome-*/chrome) \
         && test -x "$chrome" \
         && mv "$(dirname "$chrome")" /opt/orbitbot-browser \
         && ln -s /opt/orbitbot-browser/chrome /usr/local/bin/orbitbot-chrome; \
       fi \
    && test -x /usr/local/bin/orbitbot-chrome \
    && npm cache clean --force

# Only the program layer needs to be refreshed each day.
ARG PROGRAM_REFRESH
# CURL_HOME: the installers load with curl and set no limits of their own.
RUN export CURL_HOME=/tmp/curl && mkdir "$CURL_HOME" \
    && printf '%s\n' connect-timeout=20 speed-limit=1 speed-time=60 retry=5 retry-delay=5 retry-all-errors \
       > "$CURL_HOME/.curlrc" \
    && timeout 1800 npm install --global --fetch-retries=5 --fetch-timeout=60000 @anthropic-ai/claude-code && echo '::share 0.3' \
    && timeout 1800 npm install --global --fetch-retries=5 --fetch-timeout=60000 @openai/codex && echo '::share 0.6' \
    && curl -fsSL https://cursor.com/install -o /tmp/cursor.sh && timeout 1800 bash /tmp/cursor.sh \
    && mv "$(dirname "$(readlink -f /root/.local/bin/cursor-agent)")" /opt/cursor-agent \
    && ln -s /opt/cursor-agent/cursor-agent /usr/local/bin/cursor-agent && echo '::share 0.8' \
    && curl -fsSL https://antigravity.google/cli/install.sh -o /tmp/agy.sh && timeout 1800 bash /tmp/agy.sh \
    && install -m 0755 /root/.local/bin/agy /usr/local/bin/agy \
    && rm -rf "$CURL_HOME" /tmp/cursor.sh /tmp/agy.sh \
    && npm cache clean --force

COPY botctl /usr/local/bin/botctl
# The Orbi's live screen: a full XFCE desktop on display :99, shared over VNC inside the
# container only (orbitbotd proxies it; no port is published).
COPY orbitbot-desktop orbitbot-browser /usr/local/bin/
COPY orbitbot-browser.desktop /usr/share/applications/
COPY orbitbot-browser-helper.desktop /usr/share/xfce4/helpers/orbitbot-browser.desktop
RUN chmod 0755 /usr/local/bin/orbitbot-desktop /usr/local/bin/orbitbot-browser \
    && chmod 0644 /usr/share/applications/orbitbot-browser.desktop \
       /usr/share/xfce4/helpers/orbitbot-browser.desktop \
    && printf 'WebBrowser=orbitbot-browser\n' > /etc/xdg/xfce4/helpers.rc

# The browser never offers to keep a card, an address or a password: those live in OrbitBot's vault only,
# and the bubble would lie over the page. One file for Chrome for Testing, one for Debian's Chromium.
RUN for dir in /etc/opt/chrome_for_testing /etc/chromium; do \
        mkdir -p "$dir/policies/managed" \
        && printf '%s\n' '{"AutofillCreditCardEnabled":false,"AutofillAddressEnabled":false,"PasswordManagerEnabled":false,"TranslateEnabled":false}' \
            > "$dir/policies/managed/orbitbot.json" || exit 1; \
    done

# Without UTF-8 `botctl screen type` refuses every umlaut.
ENV LANG=C.UTF-8
ENV AGENT_BROWSER_EXECUTABLE_PATH=/usr/local/bin/orbitbot-chrome
