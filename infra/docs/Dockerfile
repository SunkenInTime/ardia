FROM docker.io/library/node:26.15.1-alpine@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33 AS bloody
ARG BLOODY_VERSION=0.3.2
ARG BLOODY_SHA256=e8ee56607049bf48bf3a49a1379af4e756d2dda7494cc89405b24c4eacb3d2a8
WORKDIR /tmp
RUN wget -qO bloody.tar.gz "https://github.com/madster456/bloody/releases/download/v$BLOODY_VERSION/bloody-$BLOODY_VERSION-linux-x64.tar.gz" \
  && echo "$BLOODY_SHA256  bloody.tar.gz" | sha256sum -c \
  && tar -xzf bloody.tar.gz \
  && mv "bloody-$BLOODY_VERSION-linux-x64/bloody" /usr/local/bin/
WORKDIR /src

FROM bloody AS build
COPY . ./
RUN bloody check && bloody build

FROM scratch AS app
COPY --from=build /usr/local/bin/bloody /bloody
COPY --from=build /src/out/ /out/

FROM docker.io/library/node:26.15.1-alpine@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33
WORKDIR /app
ADD app.tar ./
USER node
EXPOSE 3000
CMD ["./bloody", "serve", "out", "--port", "3000", "--host", "0.0.0.0"]
