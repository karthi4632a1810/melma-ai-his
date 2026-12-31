FROM node:20-alpine

RUN apk add --no-cache ffmpeg

WORKDIR /app
COPY server.mjs ./server.mjs

ENV PORT=8090
ENV TINYASR_DIR=/tinyasr
ENV TINYASR_MODEL=ta-te-kn-ml.tzf.gz
ENV TINYASR_DEFAULT_LANG=ta
ENV TINYASR_BEAM=4

EXPOSE 8090

HEALTHCHECK --interval=20s --timeout=5s --start-period=20s --retries=3 \
  CMD wget -qO- http://127.0.0.1:8090/health >/dev/null || exit 1

CMD ["node", "server.mjs"]
