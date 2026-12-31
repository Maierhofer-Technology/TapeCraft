FROM ubuntu:24.04 AS tools
RUN apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    git ca-certificates build-essential pkg-config autoconf automake libtool libfuse-dev libicu-dev \
    icu-devtools libxml2-dev uuid-dev libsnmp-dev libsgutils2-dev libattr1-dev libssl-dev zlib1g-dev
USER ubuntu
COPY scripts/reference-build.sh /tmp/reference-build.sh
RUN bash /tmp/reference-build.sh /home/ubuntu/tools

FROM ubuntu:24.04 AS reference
RUN apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    fuse python3 libicu74 libxml2 libsnmp40t64 libsgutils2-1.46-2 mount
COPY --from=tools /home/ubuntu/tools /home/ubuntu/tools
ENV PATH="/home/ubuntu/tools/bin:/home/ubuntu/tools/sbin:${PATH}" LD_LIBRARY_PATH="/home/ubuntu/tools/lib" RUNNER_TEMP="/tmp"
USER ubuntu
WORKDIR /home/ubuntu
COPY scripts/check-reference.py /home/ubuntu/check-reference.py
ENTRYPOINT ["python3", "check-reference.py", "--worker"]
