import constants.Ranks;

/** The type variable has the constant of `High` and that of `Rank`. */
public class ConstantOfInterfaceBounds {
    static String key() {
        return Ranks.ofHigh().first().KEY; // error: NJS0001
    }
}
