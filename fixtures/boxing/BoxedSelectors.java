public class BoxedSelectors {
    static String ofInteger(Integer i) {
        switch (i) {
            case -1:
                return "minus one";
            case 1000:
                return "thousand";
            default:
                return "other";
        }
    }

    static String ofCharacter(Character c) {
        String result = "";
        switch (c) {
            case 'a':
                result += "a";
            case 98:
                result += "b";
                break;
            case 'z':
                result += "z";
        }
        return result;
    }

    static int ofSmall(Byte b, Short s) {
        switch (b) {
            case 'a':
                switch (s) {
                    case 30000:
                        return 1;
                }
                return 2;
            case (short) 5:
                return 3;
        }
        return 4;
    }

    static String withoutGroups(Integer i) {
        try {
            switch (i) {
            }
            return "completed";
        } catch (NullPointerException e) {
            return "null";
        }
    }

    public static void main(String[] args) {
        Integer thousand = 1000;
        Integer minusOne = -1;
        Integer five = 5;
        System.out.println(ofInteger(minusOne));
        System.out.println(ofInteger(thousand));
        System.out.println(ofInteger(five));
        try {
            ofInteger(null);
        } catch (NullPointerException e) {
            System.out.println("null");
        }
        Character a = 'a';
        Character b = 'b';
        Character z = 'z';
        System.out.println(ofCharacter(a));
        System.out.println(ofCharacter(b));
        System.out.println(ofCharacter(z));
        Byte small = 97;
        Byte other = 5;
        Short s = 30000;
        Short t = 1;
        System.out.println(ofSmall(small, s));
        System.out.println(ofSmall(small, t));
        System.out.println(ofSmall(other, t));
        System.out.println(withoutGroups(five));
        System.out.println(withoutGroups(null));
    }
}
