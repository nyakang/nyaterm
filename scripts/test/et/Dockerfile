FROM debian:bookworm-slim
# Official 7.1.1 package, pinned independently of the moving repository branch.
ADD https://raw.githubusercontent.com/MisterTea/debian-et/6825b00b9cb7d8e68d5da91cd0bb0586bb79ad62/debian-source/pool/main/e/et/et_7.1.1-bookworm1_amd64.deb /tmp/et.deb
RUN echo 'b18006b9ddc9948d6ffc9bea95cd8f8af3daef2c50405f6949052570060e691e  /tmp/et.deb' | sha256sum -c - && apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends /tmp/et.deb openssh-server iproute2 && rm -rf /var/lib/apt/lists/* /tmp/et.deb && mkdir -p /run/sshd /root/.ssh && chmod 700 /root/.ssh
RUN printf 'PermitRootLogin prohibit-password\nPasswordAuthentication no\n' > /etc/ssh/sshd_config.d/et-test.conf
ENV LANG=C.UTF-8
EXPOSE 22 2022
CMD ["sh", "-c", "/usr/sbin/sshd && exec etserver"]
