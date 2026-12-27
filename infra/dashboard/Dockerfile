FROM docker.io/library/node:26.15.1-alpine@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33 AS build
RUN npm install -g pnpm@12.21.0
WORKDIR /src/apps/dashboard
COPY apps/dashboard/package.json apps/dashboard/pnpm-lock.yaml apps/dashboard/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY . /src/
RUN pnpm build && pnpm bundle

FROM scratch AS app
COPY --from=build /src/apps/dashboard/package.json /
COPY --from=build /src/apps/dashboard/bundle/ /
COPY --from=build /src/apps/dashboard/dist/client/ /dist/client/

FROM docker.io/library/node:26.15.1-alpine@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33
WORKDIR /app
ENV NODE_ENV=production PORT=3000 HOST=0.0.0.0
ADD app.tar ./
USER node
EXPOSE 3000
CMD ["node", "server.mjs"]
