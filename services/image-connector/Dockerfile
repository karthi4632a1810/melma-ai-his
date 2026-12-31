FROM node:20-alpine

WORKDIR /app

# Omit Playwright Chromium in the lightweight API container; browser automation
# runs exclusively inside the isolated flow-browser-worker container.
ENV npm_config_omit=optional
COPY package.json ./
RUN npm install --omit=dev --omit=optional && npm cache clean --force

COPY migrations ./migrations
COPY src ./src

RUN mkdir -p /data/images && chown -R node:node /app /data
USER node

EXPOSE 8095
HEALTHCHECK --interval=15s --timeout=5s --retries=5 \
  CMD wget -qO- http://127.0.0.1:8095/health || exit 1

CMD ["node", "src/server.js"]
