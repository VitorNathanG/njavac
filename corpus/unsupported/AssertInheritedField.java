class FlagBase {
    static boolean $assertionsDisabled = true;
}

class FlagUser extends FlagBase {
    static boolean read() {
        return $assertionsDisabled; // error: NJS1001
    }
}

public class AssertInheritedField {
    public static void main(String[] args) {
        System.out.println(FlagUser.read());
    }
}
