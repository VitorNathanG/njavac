public class UnicodeNames {
    static int été = 1;
    static int 名前 = 2;
    static int Ωmega = 3;
    static int € = 4;
    static int a‿b = 5;
    static int a١ = 6;
    // One character, and a letter with a combining mark.
    static int á = 7;
    static int á = 8;
    // The second name is written with escapes, and its uses are not.
    static int 𝒜 = 9;
    static int \ud840\udc00x = 10;
    // New in Unicode 16.0.
    static int Ᲊ = 11;
    // The ignorable character does not count in the first name, but does in the second one.
    static int a\u200bb = 12;
    static int a\udb40\udc01b = 13;

    static int плюс(int א, int ب) {
        int ก = א * 100;
        外: while (true) {
            while (true) {
                ก += ب;
                break 外;
            }
        }
        return ก;
    }

    public static void main(String[] args) {
        System.out.println(été + " " + 名前 + " " + Ωmega + " " + €);
        System.out.println(a‿b + " " + a١ + " " + á + " " + á);
        System.out.println(\ud835\udc9c + " " + 𠀀x + " " + Ᲊ);
        System.out.println(ab + " " + a​b + " " + a\udb40\udc01b);
        System.out.println(плюс(1, 2) + UnicodeNames.é\u0074é);
    }
}
