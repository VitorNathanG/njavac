// Nested negated constant-short-circuit chains in if, if-else, and value contexts.
public class NestedShortcutChains {
    public static void main(String[] args) {
        int v1 = 5;
        int vb = (byte) v1;
        if ((!((vb > 32766) || false)) || false) {
            v1++;
        } else {
            v1--;
        }
        System.out.println(v1);

        int big = 40000;
        if ((!((big > 32766) || false)) || false) {
            v1 += 10;
        } else {
            v1 -= 10;
        }
        System.out.println(v1);

        if ((((!((vb > 32766) || false)) || false) || false) || false) {
            v1++;
        }
        System.out.println(v1);

        if ((((!((big > 32766) || false)) || false) || false) || false) {
            v1 += 100;
        }
        System.out.println(v1);

        System.out.println((!((vb > 32766) || false)) || false);
        System.out.println((!((big > 32766) || false)) || false);
    }
}
