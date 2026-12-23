package scopes.second;

class Integer {
    public int bits;

    static Integer value() {
        Integer value = new Integer();
        value.bits = java.lang.Integer.MAX_VALUE >>> 28;
        return value;
    }
}
