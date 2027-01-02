/* Minimal source reference harness, no client/cache/media dependencies.
 * Source: 2009scape commit 88f3482b0f86f9d8e22bab6172950c664d512d33:
 * Server/src/main/core/game/world/update/NPCRenderer.kt (bit layout)
 * Server/src/main/core/game/world/update/flag/NPCFlags530.kt (flags/order)
 * Server/src/main/core/net/packet/IoBuffer.java (p1/p2, transforms, putBits)
 * Client reference/client/src/main/java/rt4/Protocol.java (run direction bit).
 * Run: java rust/tests/Npc530Reference.java > /tmp/npc530-reference.hex
 * Compare with crates/rs2009-protocol/tests/fixtures/npc530-reference.hex.
 */
import java.io.ByteArrayOutputStream;
import java.util.*;
public final class Npc530Reference {
    static final class Buffer {
        byte[] data = new byte[65536]; int bit = 0;
        void putBits(int count, int value) {
            for (int i = count - 1; i >= 0; i--, bit++)
                data[bit >> 3] |= ((value >> i) & 1) << (7 - (bit & 7));
        }
        void byteAccess() { bit = (bit + 7) & ~7; }
        void p1(int value) { putBits(8, value); }
        void p1neg(int value) { p1(-value); }
        void p1sub(int value) { p1(128 - value); }
        void p2(int value) { p1(value >> 8); p1(value); }
        byte[] bytes() { return Arrays.copyOf(data, (bit + 7) / 8); }
    }
    record Npc(int index, int id, int x, int y) {}
    static byte[] mask(Integer animation, int delay, boolean combined) {
        Buffer b = new Buffer();
        b.p1(combined ? 0x72 : 0x10);
        if (combined) {
            b.p1(201); b.p1neg(2); b.p1sub(127); // PrimaryHit
            b.p1neg(5); b.p1sub(1); // SecondaryHit
        }
        b.p2(animation); b.p1(delay); // Animate
        if (combined) { for (byte c : new byte[]{'H','i',(byte)0x80}) b.p1(c); b.p1(0); }
        return b.bytes();
    }
    // NPCFlags530.ForceChat -> IoBuffer.putString: bytes, then NUL.
    static byte[] speech(String text) {
        Buffer b = new Buffer();
        b.p1(0x20);
        for (byte c : text.getBytes(java.nio.charset.StandardCharsets.US_ASCII)) b.p1(c);
        b.p1(0);
        return b.bytes();
    }
    static byte[] packet(List<Npc> old, List<Npc> next, int target, byte[] mask) {
        Buffer b = new Buffer();
        ByteArrayOutputStream masks = new ByteArrayOutputStream();
        Map<Integer,Npc> visible = new TreeMap<>();
        for (Npc n : next) visible.put(n.index, n);
        b.putBits(8, old.size());
        for (Npc n : old) {
            Npc v = visible.remove(n.index);
            if (v == null) { b.putBits(1,1); b.putBits(2,3); continue; }
            int dx = v.x - n.x, dy = v.y - n.y;
            boolean flagged = v.index == target && mask != null;
            if (dx == 0 && dy == 0) {
                b.putBits(1, flagged ? 1 : 0);
                if (flagged) b.putBits(2,0);
            } else {
                int square = (1 - Integer.signum(dy)) * 3 + Integer.signum(dx) + 1;
                int direction = square - (square > 4 ? 1 : 0);
                boolean run = Math.max(Math.abs(dx),Math.abs(dy)) == 2;
                b.putBits(1,1); b.putBits(2,run ? 2 : 1);
                if (run) { b.putBits(1,1); b.putBits(3,direction); }
                b.putBits(3,direction); b.putBits(1,flagged ? 1 : 0);
            }
            if (flagged) masks.writeBytes(mask);
        }
        for (Npc n : visible.values()) {
            boolean flagged = n.index == target && mask != null;
            b.putBits(15,n.index); b.putBits(1,1); b.putBits(3,6);
            b.putBits(1,flagged ? 1 : 0); b.putBits(5,n.y - 3218);
            b.putBits(14,n.id); b.putBits(5,n.x - 3222);
            if (flagged) masks.writeBytes(mask);
        }
        if (masks.size() > 0) b.putBits(15,32767);
        b.byteAccess(); for (byte c : masks.toByteArray()) b.p1(c);
        return b.bytes();
    }
    static void emit(String name, List<Npc> old, List<Npc> next, int id, byte[] mask) {
        System.out.println(name + " " + HexFormat.of().formatHex(packet(old,next,id,mask)));
    }
    // Minimal original readNpcPacket/animateNpc state rules. Multiple packets
    // can share client.loop, so removing an NPC does not guarantee a new object.
    static final class NpcState {
        int lastSeenLoop = 50, seqId = 9055, priority = 10;
        void animateNpc(int animationId, int nextPriority) {
            if (animationId == -1 || seqId == -1 || nextPriority >= priority) {
                seqId = animationId; priority = nextPriority;
            }
        }
    }
    static NpcState completeRemoval(NpcState npc, int loop) {
        return npc.lastSeenLoop != loop ? null : npc;
    }
    static void sameLoopResetRegression() {
        NpcState npc = new NpcState();
        if (completeRemoval(npc,50) != npc) throw new AssertionError("same-loop reuse");
        npc.animateNpc(422,5);
        if (npc.seqId != 9055) throw new AssertionError("old priority should win");
        byte[] reset = mask(65535,0,false);
        int id = ((reset[1] & 255) << 8) | (reset[2] & 255);
        npc.animateNpc(id == 65535 ? -1 : id,0);
        if (completeRemoval(npc,50) != npc) throw new AssertionError("object retained");
        npc.animateNpc(422,5);
        if (npc.seqId != 422) throw new AssertionError("fresh life inherits no action");
    }
    public static void main(String[] args) {
        sameLoopResetRegression();
        Npc n = new Npc(7,1,3220,3221);
        var one = List.of(n); var none = List.<Npc>of();
        var attack = mask(422,2,false);
        emit("speech-arrival",none,one,7,speech("Hello there!"));
        emit("speech-retained",one,one,7,speech("Hello there!"));
        emit("speech-walk",one,List.of(new Npc(7,1,3221,3221)),7,speech("Hello there!"));
        emit("speech-empty",one,one,7,speech(""));
        emit("speech-max",one,one,7,speech("a".repeat(80)));
        emit("arrival",none,one,7,attack);
        emit("retained",one,one,7,attack);
        emit("cancel",one,one,7,mask(65535,255,false));
        emit("combined",one,one,7,mask(8754,6,true));
        emit("walk",one,List.of(new Npc(7,1,3221,3221)),7,attack);
        emit("run",one,List.of(new Npc(7,1,3222,3221)),7,attack);
        emit("unchanged",one,one,-1,null);
        emit("reset",one,one,7,mask(65535,0,false));
        emit("remove",one,none,-1,null);
        emit("replace",none,one,7,attack);
        List<Npc> many = new ArrayList<>();
        for(int i=0;i<255;i++) many.add(new Npc(i,1,3220,3221));
        emit("capacity",many,many,254,attack);
    }
}
