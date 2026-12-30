#include <enet/enet.h>
#include <stdio.h>
#include <string.h>

// Both sides are in this one program. Usually they run on two computers.
static void say(ENetPeer *to, const char *words) {
    ENetPacket *packet = enet_packet_create(words, strlen(words) + 1, ENET_PACKET_FLAG_RELIABLE);
    enet_peer_send(to, 0, packet);
}

int main(void) {
    if (enet_initialize() != 0) {
        printf("The network can't be used.\n");
        return 1;
    }
    ENetAddress address = {.port = 0};
    enet_address_set_host_ip(&address, "127.0.0.1");
    ENetHost *server = enet_host_create(&address, 4, 1, 0, 0);
    ENetHost *player = enet_host_create(NULL, 1, 1, 0, 0);
    if (!server || !player) {
        printf("No connection is possible.\n");
        return 1;
    }
    address.port = server->address.port;
    ENetPeer *connection = enet_host_connect(player, &address, 1, 0);

    int is_done = 0;
    for (int tries = 0; tries < 500 && !is_done; tries++) {
        ENetEvent event;
        while (enet_host_service(server, &event, 5) > 0) {
            if (event.type == ENET_EVENT_TYPE_CONNECT) {
                printf("Server: a player is here\n");
            } else if (event.type == ENET_EVENT_TYPE_RECEIVE) {
                printf("Server: got \"%s\"\n", (char *)event.packet->data);
                enet_packet_destroy(event.packet);
                say(event.peer, "Good luck!");
            }
        }
        while (enet_host_service(player, &event, 5) > 0) {
            if (event.type == ENET_EVENT_TYPE_CONNECT) {
                printf("Player: connected\n");
                say(connection, "I am ready");
            } else if (event.type == ENET_EVENT_TYPE_RECEIVE) {
                printf("Player: got \"%s\"\n", (char *)event.packet->data);
                enet_packet_destroy(event.packet);
                is_done = 1;
            }
        }
    }

    enet_host_destroy(player);
    enet_host_destroy(server);
    enet_deinitialize();
    return !is_done;
}
