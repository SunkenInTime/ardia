FROM docker.io/clickhouse/clickhouse-server:26.10.39@sha256:acacbb071e60c13e19a2129d307a5d2abf57739b9802ae4caa217d6113fa4dc6
COPY --chmod=0644 clickhouse/config.d/ardia.xml /etc/clickhouse-server/config.d/ardia.xml
COPY --chmod=0644 clickhouse/users.d/ardia.xml /etc/clickhouse-server/users.d/ardia.xml
COPY --chmod=0644 clickhouse/schema.sql /etc/ac/schema.sql
COPY --chmod=0755 clickhouse/start.sh /usr/local/bin/ac-clickhouse
RUN chmod 0755 /etc/ac /etc/clickhouse-server/users.d
ENV CLICKHOUSE_SKIP_USER_SETUP=1
CMD ["/usr/local/bin/ac-clickhouse"]
ENTRYPOINT []
