FROM node:20-alpine

WORKDIR /app

COPY server/package.json server/yarn.lock ./

RUN corepack enable
RUN yarn install --production --frozen-lockfile

COPY . .

EXPOSE 50051

CMD ["node", "server/server.js"]
