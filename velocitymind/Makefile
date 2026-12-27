CC = gcc
CFLAGS = -Os -Wall -Wextra -Werror -pthread
LDFLAGS = -pthread
LIBS = -lsqlite3

.PHONY: all clean

all: velocitymind

velocitymind: daemon.c
	$(CC) $(CFLAGS) -o velocitymind daemon.c $(LDFLAGS) $(LIBS)

clean:
	rm -f velocitymind
