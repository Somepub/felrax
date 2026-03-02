FROM node:20-alpine

WORKDIR /app

COPY package.json yarn.lock ./

RUN corepack enable
RUN yarn install --production --frozen-lockfile

COPY . .

EXPOSE 50051

ENV NODE_ENV=production

CMD ["node", "server/server.js"]
