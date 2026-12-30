FROM docker.io/library/node:26.15.1-alpine@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33 AS node

FROM docker.io/library/nginx:1.31.11-alpine@sha256:25a0ee122bb000ec1286aa01f6dd34c8e01fb1a2c730e723398c513093cdc2c8
COPY --from=node /usr/local/bin/node /usr/local/bin/node
RUN apk add --no-cache libstdc++ libatomic && node --version
ENV NODE_ENV=production NGINX_ENTRYPOINT_LOCAL_RESOLVERS=1
COPY nginx.conf /etc/nginx/templates/default.conf.template
COPY dist/html/ /usr/share/nginx/html/
WORKDIR /app
COPY dist/server/ ./
COPY start.mjs ./
RUN node server.mjs --help > /dev/null
EXPOSE 8080
ENTRYPOINT ["node", "start.mjs"]
CMD ["/docker-entrypoint.sh", "nginx", "-g", "daemon off;"]
